//! A song's audio as it arrives: blocks fetched side by side, the one being played first.
//! A song starts once its first block is here, and a jump moves the download to it.

use std::io::{Error, ErrorKind, Read, Seek, SeekFrom};
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;

/// The first block is small, so a song starts at once; about 3 s of Opus.
const FIRST: u64 = 64 << 10;
const BLOCK: u64 = 256 << 10;
const WORKERS: usize = 4;
const RETRIES: u32 = 6;
/// A server that sends nothing for this long is asked again (its second host, at once).
const STALL: Duration = Duration::from_secs(8);
/// How long a reader waits for a block: longer than all the retries of one take.
const PATIENCE: Duration = Duration::from_secs(60);

pub enum Media {
    /// One file, fetched by ranges.
    File { url: String, size: u64 },
    /// HLS segments, a block each.
    Segments(Vec<String>),
}

type Fut<T> = Pin<Box<dyn Future<Output = T> + Send>>;
/// Asks for a fresh URL of the same file, when the one there is gets refused.
pub type Refresh = Arc<dyn Fn() -> Fut<anyhow::Result<String>> + Send + Sync>;
/// What to do with the whole file once it's here.
pub type Whole = Box<dyn FnOnce(Vec<u8>) + Send>;

struct State {
    blocks: Vec<Option<Bytes>>,
    taken: Vec<bool>,
    missing: usize,
    error: Option<String>,
    refused: bool,
    whole: Option<Whole>,
}

struct Shared {
    /// The file's size; 0 for segments.
    size: u64,
    count: usize,
    state: Mutex<State>,
    arrived: Condvar,
    /// The block being read: what comes from it on is fetched first.
    at: AtomicUsize,
    /// How many blocks to fetch: a song only pointed at takes its first ones.
    limit: AtomicUsize,
    work: tokio::sync::Notify,
}

fn block_of(pos: u64) -> usize {
    if pos < FIRST { 0 } else { 1 + ((pos - FIRST) / BLOCK) as usize }
}

fn start_of(block: usize) -> u64 {
    if block == 0 { 0 } else { FIRST + (block as u64 - 1) * BLOCK }
}

impl Shared {
    fn new(size: u64, count: usize, limit: usize, whole: Option<Whole>) -> Self {
        Self {
            size,
            count,
            state: Mutex::new(State { blocks: vec![None; count], taken: vec![false; count], missing: count, error: None, refused: false, whole }),
            arrived: Condvar::new(),
            at: AtomicUsize::new(0),
            limit: AtomicUsize::new(limit),
            work: tokio::sync::Notify::new(),
        }
    }

    /// The next block to fetch: `Err(true)` when there's none left, `Err(false)` when the
    /// rest waits for the song to be played.
    fn claim(&self) -> Result<usize, bool> {
        let mut s = self.state.lock().unwrap();
        if s.error.is_some() {
            return Err(true);
        }
        let (at, limit) = (self.at.load(Relaxed).min(self.count), self.limit.load(Relaxed));
        // What's being read is fetched even when the song is on hold.
        let limit = limit.max(at + 2).min(self.count);
        let next = (at..limit).chain(0..at.min(limit)).find(|&i| !s.taken[i]);
        match next {
            Some(i) => {
                s.taken[i] = true;
                Ok(i)
            }
            None => Err(s.taken.iter().all(|t| *t)),
        }
    }

    fn put(&self, block: usize, data: Bytes) {
        let (parts, whole) = {
            let mut s = self.state.lock().unwrap();
            s.blocks[block] = Some(data);
            s.missing -= 1;
            let whole = if s.missing == 0 { s.whole.take() } else { None };
            (whole.is_some().then(|| s.blocks.iter().flatten().cloned().collect::<Vec<_>>()), whole)
        };
        self.arrived.notify_all();
        if let (Some(parts), Some(whole)) = (parts, whole) {
            tokio::task::spawn_blocking(move || whole(parts.concat()));
        }
    }

    fn fail(&self, error: String, refused: bool) {
        let mut s = self.state.lock().unwrap();
        s.error.get_or_insert(error);
        s.refused |= refused;
        drop(s);
        self.arrived.notify_all();
        self.work.notify_waiters();
    }

    fn block(&self, i: usize) -> std::io::Result<Bytes> {
        if self.at.swap(i, Relaxed) != i {
            self.work.notify_waiters();
        }
        let until = Instant::now() + PATIENCE;
        let mut s = self.state.lock().unwrap();
        loop {
            if let Some(b) = &s.blocks[i] {
                return Ok(b.clone());
            }
            if let Some(e) = &s.error {
                return Err(Error::other(e.clone()));
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Error::new(ErrorKind::TimedOut, "the download stopped"));
            }
            s = self.arrived.wait_timeout(s, left).unwrap().0;
        }
    }
}

/// The download of one song; dropping the last copy stops it.
#[derive(Clone)]
pub struct Buffer {
    shared: Arc<Shared>,
    _tasks: Arc<tokio::task::JoinSet<()>>,
}

impl Buffer {
    /// Starts fetching `media`: its first `ahead` blocks until [`Buffer::fill`]. Has to be
    /// called inside the engine's runtime.
    pub fn start(http: reqwest::Client, media: Media, ua: &'static str, ahead: usize, refresh: Option<Refresh>, whole: Option<Whole>) -> Self {
        let (size, count) = match &media {
            Media::File { size, .. } => (*size, block_of(size.saturating_sub(1)) + 1),
            Media::Segments(urls) => (0, urls.len()),
        };
        let shared = Arc::new(Shared::new(size, count, ahead, whole));
        let source = Arc::new(Source { http, ua, media: tokio::sync::Mutex::new((media, 0)), refresh });
        let mut tasks = tokio::task::JoinSet::new();
        for _ in 0..WORKERS.min(count) {
            tasks.spawn(work(shared.clone(), source.clone()));
        }
        Self { shared, _tasks: Arc::new(tasks) }
    }

    /// A song that's here already, from the disk cache.
    pub fn whole(data: Vec<u8>) -> Self {
        let size = data.len() as u64;
        let data = Bytes::from(data);
        let count = block_of(size.saturating_sub(1)) + 1;
        let shared = Shared::new(size, count, count, None);
        {
            let mut s = shared.state.lock().unwrap();
            s.missing = 0;
            for i in 0..count {
                s.taken[i] = true;
                s.blocks[i] = Some(data.slice(start_of(i) as usize..start_of(i + 1).min(size) as usize));
            }
        }
        Self { shared: Arc::new(shared), _tasks: Default::default() }
    }

    /// The song is going to play: fetch all of it.
    pub fn fill(&self) {
        self.shared.limit.store(usize::MAX, Relaxed);
        self.shared.work.notify_waiters();
    }

    /// Another song is playing: leave the rest of this one for when it's its turn.
    pub fn hold(&self, ahead: usize) {
        self.shared.limit.store(ahead, Relaxed);
    }

    pub fn failed(&self) -> bool {
        self.shared.state.lock().unwrap().error.is_some()
    }

    /// YouTube refused the file, with a fresh URL too.
    pub fn refused(&self) -> bool {
        self.shared.state.lock().unwrap().refused
    }

    /// Block `i`, once it's here.
    pub fn block(&self, i: usize) -> std::io::Result<Bytes> {
        self.shared.block(i)
    }

    /// The last `n` bytes of the file, when they're here.
    pub fn tail(&self, n: usize) -> Vec<u8> {
        let s = self.shared.state.lock().unwrap();
        let last = s.blocks.len().saturating_sub(2);
        let all: Vec<u8> = s.blocks[last..].iter().flatten().flat_map(|b| b.iter().copied()).collect();
        all[all.len().saturating_sub(n)..].to_vec()
    }

    pub fn reader(&self) -> Reader {
        Reader { buffer: self.clone(), pos: 0 }
    }
}

/// The file as Symphonia reads it: seekable, its length known.
pub struct Reader {
    buffer: Buffer,
    pos: u64,
}

impl Read for Reader {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.pos >= self.buffer.shared.size || out.is_empty() {
            return Ok(0);
        }
        let i = block_of(self.pos);
        let data = self.buffer.block(i)?;
        let from = (self.pos - start_of(i)) as usize;
        let n = out.len().min(data.len().saturating_sub(from));
        out[..n].copy_from_slice(&data[from..from + n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for Reader {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let pos = match to {
            SeekFrom::Start(p) => Some(p),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
            SeekFrom::End(d) => self.buffer.shared.size.checked_add_signed(d),
        };
        self.pos = pos.ok_or_else(|| Error::from(ErrorKind::InvalidInput))?;
        Ok(self.pos)
    }
}

impl symphonia::core::io::MediaSource for Reader {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.buffer.shared.size)
    }
}

struct Source {
    http: reqwest::Client,
    ua: &'static str,
    /// What's fetched, and how many times its URL was replaced.
    media: tokio::sync::Mutex<(Media, u32)>,
    refresh: Option<Refresh>,
}

impl Source {
    async fn url(&self, block: usize) -> (String, u32) {
        let slot = self.media.lock().await;
        let url = match &slot.0 {
            Media::File { url, size } => format!("{url}&range={}-{}", start_of(block), start_of(block + 1).min(*size) - 1),
            Media::Segments(urls) => urls[block].clone(),
        };
        (url, slot.1)
    }

    /// Replaces a refused URL; one of the workers does it for all.
    async fn renew(&self, version: u32) -> bool {
        let mut slot = self.media.lock().await;
        if slot.1 != version {
            return true;
        }
        let (Some(refresh), Media::File { size, .. }) = (&self.refresh, &slot.0) else { return false };
        if version >= 1 {
            return false;
        }
        let size = *size;
        match refresh().await {
            Ok(url) => {
                *slot = (Media::File { url, size }, version + 1);
                true
            }
            Err(e) => {
                log::warn!("no fresh stream URL: {e:#}");
                false
            }
        }
    }
}

async fn work(shared: Arc<Shared>, source: Arc<Source>) {
    loop {
        // Asked for before looking, so work that comes in between isn't missed.
        let more = shared.work.notified();
        tokio::pin!(more);
        more.as_mut().enable();
        let block = match shared.claim() {
            Ok(i) => i,
            Err(true) => return,
            Err(false) => {
                more.await;
                continue;
            }
        };
        let (mut attempt, mut second) = (0, false);
        loop {
            let (mut url, version) = source.url(block).await;
            if second && let Some(other) = second_host(&url) {
                url = other;
            }
            match fetch(&source.http, &url, source.ua).await {
                Ok(data) if shared.size == 0 || data.len() as u64 == start_of(block + 1).min(shared.size) - start_of(block) => {
                    shared.put(block, data);
                    break;
                }
                Ok(data) if attempt >= RETRIES => return shared.fail(format!("short read: {} bytes", data.len()), false),
                Err(e) if forbidden(&e) => {
                    if !source.renew(version).await {
                        return shared.fail("YouTube refused the stream (403)".into(), true);
                    }
                    continue;
                }
                Err(e) if attempt >= RETRIES => return shared.fail(format!("{e:#}"), false),
                Err(e) => {
                    log::info!("block {block}: {e:#}");
                    second = !second;
                }
                Ok(_) => {}
            }
            attempt += 1;
            tokio::time::sleep(Duration::from_millis(150 * (attempt * attempt) as u64)).await;
        }
    }
}

fn forbidden(e: &anyhow::Error) -> bool {
    e.downcast_ref::<reqwest::Error>().and_then(reqwest::Error::status) == Some(reqwest::StatusCode::FORBIDDEN)
}

/// Errors leave the URL out: it carries the connection's address and signatures.
async fn fetch(http: &reqwest::Client, url: &str, ua: &str) -> anyhow::Result<Bytes> {
    let stalled = |_| anyhow::anyhow!("no data for {} s", STALL.as_secs());
    let mut resp = tokio::time::timeout(STALL, http.get(url).header("User-Agent", ua).send())
        .await
        .map_err(stalled)?
        .and_then(reqwest::Response::error_for_status)
        .map_err(reqwest::Error::without_url)?;
    let mut buf = bytes::BytesMut::with_capacity(resp.content_length().unwrap_or(0) as usize);
    while let Some(chunk) = tokio::time::timeout(STALL, resp.chunk()).await.map_err(stalled)?.map_err(reqwest::Error::without_url)? {
        buf.extend_from_slice(&chunk);
    }
    Ok(buf.freeze())
}

fn host_of(url: &str) -> Option<&str> {
    url.split_once("://")?.1.split(['/', ':', '?']).next()
}

/// The same googlevideo URL on the second host YouTube names for it (#342), as its web
/// player falls back to: `mn` lists the server cluster of the host the URL is on and a
/// second one, `fvip` which server of that second one ("rr{fvip}---{mn[1]}"). `None` for
/// any other URL, and for one already there.
fn second_host(url: &str) -> Option<String> {
    let host = host_of(url)?;
    if !host.ends_with(".googlevideo.com") {
        return None;
    }
    // In the query ("&mn=…"), or in the path as HLS segments have them ("/mn/…/").
    let param = |name: &str| {
        let (path, query) = url.split_once('?').unwrap_or((url, ""));
        query.split('&').find_map(|p| p.strip_prefix(name)?.strip_prefix('=')).or_else(|| {
            let mut parts = path.split('/');
            parts.find(|p| *p == name)?;
            parts.next()
        })
    };
    // Commas come percent-encoded too ("sn-a%2Csn-b").
    let mn = param("mn")?.replace("%2C", ",").replace("%2c", ",");
    let cluster = mn.split(',').nth(1)?;
    let server = param("fvip")?;
    let fits = |s: &str, ok: fn(char) -> bool| !s.is_empty() && s.chars().all(ok);
    if !cluster.starts_with("sn-") || !fits(cluster, |c| c.is_ascii_alphanumeric() || c == '-') || !fits(server, |c| c.is_ascii_digit()) {
        return None;
    }
    let next = format!("rr{server}---{cluster}.googlevideo.com");
    (next != host).then(|| url.replacen(&format!("//{host}"), &format!("//{next}"), 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_cover_the_file_without_gaps() {
        assert_eq!((block_of(0), block_of(FIRST - 1), block_of(FIRST), block_of(FIRST + BLOCK)), (0, 0, 1, 2));
        for i in 0..5 {
            assert_eq!(block_of(start_of(i)), i);
            assert_eq!(block_of(start_of(i + 1) - 1), i);
        }
    }

    #[test]
    fn a_whole_file_reads_and_seeks() {
        let data: Vec<u8> = (0..700_000u32).map(|i| (i % 251) as u8).collect();
        let b = Buffer::whole(data.clone());
        let mut r = b.reader();
        let mut out = Vec::new();
        r.read_to_end(&mut out).unwrap();
        assert_eq!(out, data);
        r.seek(SeekFrom::Start(400_000)).unwrap();
        let mut two = [0; 2];
        r.read_exact(&mut two).unwrap();
        assert_eq!(two, data[400_000..400_002]);
        assert_eq!(b.tail(100), data[data.len() - 100..]);
    }

    #[test]
    fn the_block_being_played_goes_first_and_the_rest_waits() {
        let s = Shared::new(FIRST + 4 * BLOCK, 5, 2, None);
        assert_eq!((s.claim(), s.claim(), s.claim()), (Ok(0), Ok(1), Err(false)));
        s.limit.store(usize::MAX, Relaxed);
        s.at.store(4, Relaxed);
        assert_eq!((s.claim(), s.claim(), s.claim(), s.claim()), (Ok(4), Ok(2), Ok(3), Err(true)));
    }
}
