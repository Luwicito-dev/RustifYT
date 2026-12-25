//! Solves the challenges on signed-in stream URLs (the `sig` signature and the `n`
//! throttling parameter) with yt-dlp's EJS solver, run in an embedded QuickJS, so no
//! Node or yt-dlp process is involved.
//!
//! A player script is preprocessed once per player version and cached on disk, along
//! with its compiled bytecode (source and debug info stripped). Loading that takes a
//! fraction of parsing the 4 MB script, so the worker thread can exit soon after each
//! burst of solves and give QuickJS's ~20 MB back instead of holding it all session.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::{RecvTimeoutError, Sender};
use rquickjs::{Context, Runtime, qjs};
use tokio::sync::oneshot;

/// yt-dlp/ejs 0.9.0 (Unlicense; the lib bundles meriyah 7.4.2, ISC, and astring 1.9.0, MIT).
const LIB: &str = include_str!("../assets/ejs/yt.solver.lib.min.js");
const CORE: &str = include_str!("../assets/ejs/yt.solver.core.js");
/// What the lib needs that QuickJS doesn't have: it copies syntax tree nodes, plain data.
const SHIM: &str = "globalThis.structuredClone ??= (x) => JSON.parse(JSON.stringify(x));";
/// Their version, which names the folder of the players they prepared: another's aren't
/// solved with.
const EJS: &str = "0.9.0";
/// A song's resolve and the next one's prefetch solve within seconds of each other.
const IDLE: Duration = Duration::from_secs(20);
/// YouTube rolls out new player versions every few days.
const PLAYER_TTL: Duration = Duration::from_secs(3600);
/// Far longer than preparing a player or a solve takes, even on a slow machine.
const JS_LIMIT: Duration = Duration::from_secs(60);

/// The player versions kept prepared on disk for each script (~4 MB each): YouTube goes
/// back and forth between two while it rolls one out.
const KEPT: usize = 2;

/// Which of a player version's scripts: a client is answered with challenges for its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    /// The web clients'.
    Web,
    /// The TV clients', whose signature timestamp has 8 digits.
    Tv,
}

impl Script {
    fn path(self) -> &'static str {
        match self {
            Self::Web => "player_ias.vflset/en_US/base.js",
            Self::Tv => "player_ias_tcl.vflset/en_US/base.js",
        }
    }

    /// The name of player `id`'s files, without their extension.
    fn stem(self, id: &str) -> String {
        match self {
            Self::Web => id.to_owned(),
            Self::Tv => format!("{id}-tv"),
        }
    }

    fn of_stem(stem: &str) -> Self {
        if stem.ends_with("-tv") { Self::Tv } else { Self::Web }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Player {
    pub id: String,
    pub sts: u32,
    script: Script,
}

type Reply<T> = oneshot::Sender<anyhow::Result<T>>;

struct Job {
    path: PathBuf,
    n: Option<String>,
    sig: Option<String>,
    reply: Reply<(Option<String>, Option<String>)>,
}

/// The current player of one script.
#[derive(Default)]
struct Slot {
    /// Held while the version is checked and prepared, which is so done once for all.
    preparing: tokio::sync::Mutex<()>,
    player: Mutex<Option<(Player, Instant)>>,
    /// When preparing a player last failed: each song would otherwise download
    /// base.js (~2.5 MB) and preprocess it again.
    failed: Mutex<Option<Instant>>,
}

impl Slot {
    fn fresh(&self) -> Option<Player> {
        self.player.lock().unwrap().as_ref().filter(|(_, at)| at.elapsed() < PLAYER_TTL).map(|(p, _)| p.clone())
    }
}

pub struct Solver {
    dir: PathBuf,
    worker: Mutex<Option<Sender<Job>>>,
    web: Slot,
    tv: Slot,
    turns: Turns,
    /// The web player is the one of last time, still to be checked.
    doubt: AtomicBool,
}

impl Solver {
    pub fn new(data_dir: &Path) -> Self {
        let all = data_dir.join("ejs");
        remove_other_versions(&all);
        let dir = all.join(EJS);
        // Only what writes that never finished left behind.
        crate::cache::trim(&dir, ".sts", u64::MAX, |_, _| false);
        // The first song after opening the app doesn't wait for the version to be checked:
        // the one of last time still solves, and `warm` looks for a newer one behind it.
        let web = Slot::default();
        *web.player.lock().unwrap() = last(&dir).map(|p| (p, Instant::now()));
        let doubt = AtomicBool::new(web.player.lock().unwrap().is_some());
        Self { dir, worker: Mutex::new(None), web, tv: Slot::default(), turns: Turns::default(), doubt }
    }

    fn slot(&self, script: Script) -> &Slot {
        match script {
            Script::Web => &self.web,
            Script::Tv => &self.tv,
        }
    }

    /// The current player version, preprocessed and ready to solve with.
    pub async fn player(&self, http: &reqwest::Client, script: Script) -> anyhow::Result<Player> {
        let slot = self.slot(script);
        let _preparing = slot.preparing.lock().await;
        if let Some(p) = slot.fresh() {
            return Ok(p);
        }
        if slot.failed.lock().unwrap().is_some_and(|at| at.elapsed() < Duration::from_secs(600)) {
            anyhow::bail!("the player couldn't be prepared a moment ago");
        }
        let res = self.prepare(http, script).await;
        match &res {
            Ok(p) => *slot.player.lock().unwrap() = Some((p.clone(), Instant::now())),
            Err(_) => *slot.failed.lock().unwrap() = Some(Instant::now()),
        }
        res
    }

    async fn prepare(&self, http: &reqwest::Client, script: Script) -> anyhow::Result<Player> {
        let iframe = http.get("https://www.youtube.com/iframe_api").send().await?.error_for_status()?.text().await?;
        let id = player_id(&iframe).ok_or_else(|| anyhow::anyhow!("no player version in iframe_api"))?;
        let stem = script.stem(&id);
        let (js, noted) = (self.dir.join(format!("{stem}.js")), self.dir.join(format!("{stem}.sts")));
        let sts = match kept(&js, &noted) {
            Some(sts) => {
                // How long ago tells which versions were used last (`remove_old`).
                let _ = std::fs::File::options().write(true).open(&noted).and_then(|f| f.set_modified(std::time::SystemTime::now()));
                sts
            }
            None => {
                let t = Instant::now();
                let url = format!("https://www.youtube.com/s/player/{id}/{}", script.path());
                let base = http.get(url).send().await?.error_for_status()?.text().await?;
                let sts = signature_timestamp(&base).ok_or_else(|| anyhow::anyhow!("no signatureTimestamp in player {stem}"))?;
                let pre = self.turns.take(script, move |stop| preprocess(&base, stop)).await.map_err(|e| e.context(format!("preparing player {stem}")))?;
                keep(&js, &noted, &pre, sts)?;
                remove_old(&self.dir, script);
                log::info!("player {stem} preprocessed in {:?}", t.elapsed());
                sts
            }
        };
        Ok(Player { id, sts, script })
    }

    /// A player has been prepared, so solving won't wait for a download and preprocess
    /// (an expired one only re-checks the version; a new version is rare).
    pub fn ready(&self, script: Script) -> bool {
        self.slot(script).preparing.try_lock().is_ok() && self.slot(script).player.lock().unwrap().is_some()
    }

    /// The player prepared last, at once, and whether its version is due a check. One a
    /// little old still solves: its timestamp goes with the request.
    pub fn prepared(&self, script: Script) -> Option<(Player, bool)> {
        self.slot(script).player.lock().unwrap().as_ref().map(|(p, at)| (p.clone(), at.elapsed() >= PLAYER_TTL))
    }

    /// Prepare the current player and load it into the worker ahead of the first song.
    pub async fn warm(&self, http: &reqwest::Client, script: Script) -> anyhow::Result<()> {
        let player = self.player(http, script).await?;
        self.solve(&player, None, None).await?;
        if script == Script::Web && self.doubt.swap(false, Ordering::Relaxed) {
            let now = self.prepare(http, script).await?;
            *self.web.player.lock().unwrap() = Some((now.clone(), Instant::now()));
            if now != player {
                self.solve(&now, None, None).await?;
            }
        }
        Ok(())
    }

    pub async fn solve(&self, player: &Player, n: Option<String>, sig: Option<String>) -> anyhow::Result<(Option<String>, Option<String>)> {
        let stem = player.script.stem(&player.id);
        let path = self.dir.join(format!("{stem}.js"));
        let (reply, rx) = oneshot::channel();
        self.send(Job { path: path.clone(), n: n.clone(), sig: sig.clone(), reply })?;
        let res = match rx.await {
            Ok(res) => res,
            // The worker hit its idle timeout just as the job arrived; a new one takes it.
            Err(_) => {
                let (reply, rx) = oneshot::channel();
                self.send(Job { path, n, sig, reply })?;
                rx.await?
            }
        };
        // Which of YouTube's player versions it failed on: a new one can break the solver
        // (#411), and a report's log should say which (#455).
        res.map_err(|e| e.context(format!("player {stem}")))
    }

    /// Hand a job to the worker, starting it if it has exited.
    fn send(&self, mut job: Job) -> anyhow::Result<()> {
        let mut worker = self.worker.lock().unwrap();
        if let Some(tx) = worker.as_ref() {
            match tx.send(job) {
                Ok(()) => return Ok(()),
                Err(e) => job = e.0, // it went idle and exited
            }
        }
        let (tx, rx) = crossbeam_channel::unbounded();
        std::thread::Builder::new().name("jsc".into()).spawn(move || {
            let mut loaded: Option<(PathBuf, Runtime, Context)> = None;
            loop {
                match rx.recv_timeout(IDLE) {
                    Ok(Job { path, n, sig, reply }) => {
                        if loaded.as_ref().is_none_or(|(p, ..)| *p != path) {
                            loaded = None;
                            match load(&path) {
                                Ok((rt, ctx)) => loaded = Some((path, rt, ctx)),
                                Err(e) => {
                                    let _ = reply.send(Err(e));
                                    continue;
                                }
                            }
                        }
                        let (_, rt, ctx) = loaded.as_ref().unwrap();
                        watchdog(rt);
                        let _ = reply.send(solve(ctx, n, sig));
                    }
                    Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return,
                }
            }
        })?;
        tx.send(job).map_err(|_| anyhow::anyhow!("solver thread failed to start"))?;
        *worker = Some(tx);
        Ok(())
    }
}

/// Asked while a script is prepared: whether to stop.
type Stop = Arc<dyn Fn() -> bool + Send + Sync>;

/// The turns the two scripts take at being prepared, one at a time: each takes some 250 MB
/// meanwhile. The web script goes first, since songs wait for it: the TV one, which is only
/// ever prepared behind them, stops for it and starts over.
#[derive(Default)]
struct Turns {
    turn: Arc<tokio::sync::Mutex<()>>,
    /// Web scripts being prepared or waiting for their turn.
    web: Arc<AtomicUsize>,
}

/// One of `Turns::web`, until dropped.
struct Web(Arc<AtomicUsize>);

impl Drop for Web {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Turns {
    /// Runs `job` when it's `script`'s turn, on a thread of its own: the other script's
    /// solves don't wait for it.
    async fn take<T: Send + 'static>(&self, script: Script, job: impl Fn(&Stop) -> anyhow::Result<T> + Send + Sync + 'static) -> anyhow::Result<T> {
        let job = Arc::new(job);
        let _first = (script == Script::Web).then(|| {
            self.web.fetch_add(1, Ordering::Relaxed);
            Web(self.web.clone())
        });
        loop {
            // Held by the thread, which goes on should this be dropped.
            let turn = self.turn.clone().lock_owned().await;
            let stopped = Arc::new(AtomicBool::new(false));
            let stop: Stop = Arc::new({
                let (web, stopped) = (self.web.clone(), stopped.clone());
                move || {
                    let stop = script == Script::Tv && web.load(Ordering::Relaxed) > 0;
                    stopped.fetch_or(stop, Ordering::Relaxed);
                    stop
                }
            });
            let (reply, rx) = oneshot::channel();
            let job = job.clone();
            std::thread::Builder::new().name("jsc-prepare".into()).spawn(move || {
                let done = job(&stop);
                drop(turn);
                let _ = reply.send(done);
            })?;
            match rx.await? {
                Err(_) if stopped.load(Ordering::Relaxed) => log::info!("the TV player script waits for the web one, which goes first"),
                done => return done,
            }
        }
    }
}

/// Removes what other versions of the solver prepared: before `EJS` it was in `all` itself.
fn remove_other_versions(all: &Path) {
    for f in std::fs::read_dir(all).into_iter().flatten().flatten().filter(|f| f.file_name() != EJS) {
        let _ = if f.file_type().is_ok_and(|t| t.is_dir()) { std::fs::remove_dir_all(f.path()) } else { std::fs::remove_file(f.path()) };
    }
}

/// The web player used last, if it was not long ago.
fn last(dir: &Path) -> Option<Player> {
    const OLD: Duration = Duration::from_secs(3 * 24 * 3600);
    let notes = std::fs::read_dir(dir).ok()?.flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "sts"));
    let (at, noted) = notes
        .filter(|p| p.file_stem().and_then(|s| s.to_str()).is_some_and(|s| Script::of_stem(s) == Script::Web))
        .filter_map(|p| Some((std::fs::metadata(&p).and_then(|m| m.modified()).ok()?, p)))
        .max()?;
    if at.elapsed().is_ok_and(|e| e > OLD) {
        return None;
    }
    let sts = kept(&noted.with_extension("js"), &noted)?;
    Some(Player { id: noted.file_stem()?.to_str()?.to_owned(), sts, script: Script::Web })
}

/// The signature timestamp of the player prepared in `js`, noted once that was whole.
fn kept(js: &Path, noted: &Path) -> Option<u32> {
    std::fs::read_to_string(noted).ok()?.trim().parse().ok().filter(|_| js.exists())
}

/// Puts a prepared player where `kept` finds it. The script goes first, whole and on the
/// disk: whatever cuts this short, a crash or the power, the note never stands for less.
fn keep(js: &Path, noted: &Path, pre: &str, sts: u32) -> std::io::Result<()> {
    crate::cache::write_atomic(js, pre.as_bytes())?;
    std::fs::File::options().write(true).open(js)?.sync_all()?;
    crate::cache::write_atomic(noted, sts.to_string().as_bytes())
}

/// Removes `script`'s prepared players but the `KEPT` used last.
fn remove_old(dir: &Path, script: Script) {
    // A write under way may be the other script's.
    let files: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path()).filter(|p| p.extension().is_none_or(|e| e != "tmp")).collect();
    let stem = |p: &Path| p.file_stem().and_then(|s| s.to_str()).filter(|s| Script::of_stem(s) == script).map(str::to_owned);
    let mut players: Vec<_> = files
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "sts"))
        .filter_map(|p| Some((std::fs::metadata(p).and_then(|m| m.modified()).ok()?, stem(p)?)))
        .collect();
    players.sort_by(|a, b| b.cmp(a));
    players.truncate(KEPT);
    for f in &files {
        if stem(f).is_some_and(|s| players.iter().all(|(_, kept)| *kept != s)) {
            let _ = std::fs::remove_file(f);
        }
    }
}

fn js_err(ctx: &rquickjs::Ctx, e: rquickjs::Error) -> anyhow::Error {
    if matches!(e, rquickjs::Error::Exception) {
        let ex = ctx.catch();
        let msg = ex.as_exception().map(|x| x.to_string()).or_else(|| ex.as_string().and_then(|s| s.to_string().ok()));
        anyhow::anyhow!("js: {}", msg.unwrap_or_else(|| "exception".into()))
    } else {
        anyhow::anyhow!("js: {e}")
    }
}

/// Stop what `rt` runs from now on after `JS_LIMIT`: YouTube's script hanging would
/// otherwise hold up every song's solve for good.
fn watchdog(rt: &Runtime) {
    let deadline = Instant::now() + JS_LIMIT;
    rt.set_interrupt_handler(Some(Box::new(move || Instant::now() >= deadline)));
}

/// Parse the player and extract its solver functions into a standalone script.
fn preprocess(base: &str, stop: &Stop) -> anyhow::Result<String> {
    let rt = Runtime::new()?;
    rt.set_max_stack_size(64 << 20);
    let (deadline, stop) = (Instant::now() + JS_LIMIT, stop.clone());
    rt.set_interrupt_handler(Some(Box::new(move || Instant::now() >= deadline || stop())));
    let ctx = Context::full(&rt)?;
    ctx.with(|ctx| {
        let input = serde_json::json!({"type": "player", "player": base, "output_preprocessed": true, "requests": []});
        let src = format!("{SHIM}\n{LIB}\nfunction require(name) {{ return lib.lib[name]; }}\n{CORE}\nJSON.stringify(jsc.default({input}))");
        let out: String = ctx.eval(src).map_err(|e| js_err(&ctx, e))?;
        let v: serde_json::Value = serde_json::from_str(&out)?;
        v["preprocessed_player"].as_str().map(str::to_owned).ok_or_else(|| anyhow::anyhow!("solver returned no player: {out:.200}"))
    })
}

fn load(path: &Path) -> anyhow::Result<(Runtime, Context)> {
    let t = std::time::Instant::now();
    let rt = Runtime::new()?;
    rt.set_max_stack_size(64 << 20);
    watchdog(&rt);
    let ctx = Context::full(&rt)?;
    let cached = path.with_extension("qbc");
    let fresh = match std::fs::read(&cached) {
        Ok(bc) => ctx.with(|ctx| run_bytecode(&ctx, &bc)).inspect_err(|e| log::info!("jsc: cached bytecode unusable ({e:#}); recompiling")).is_err(),
        Err(_) => true,
    };
    if fresh {
        let bc = compile(&std::fs::read_to_string(path)?)?;
        ctx.with(|ctx| run_bytecode(&ctx, &bc))?;
        let _ = crate::cache::write_atomic(&cached, &bc);
    }
    log::debug!("jsc: loaded solver in {:?}", t.elapsed());
    Ok((rt, ctx))
}

/// Compile the preprocessed solver (a function body that fills `_result`) to bytecode
/// that defines the global `_r`.
fn compile(pre: &str) -> anyhow::Result<Vec<u8>> {
    let rt = Runtime::new()?;
    rt.set_max_stack_size(64 << 20);
    watchdog(&rt);
    let ctx = Context::full(&rt)?;
    // QuickJS's parser wants a NUL after the source.
    let src = format!("var _r = {{n: null, sig: null}};\n(function (_result) {{\n{pre}\n}})(_r);\n\0");
    ctx.with(|ctx| unsafe {
        let c = ctx.as_raw().as_ptr();
        let flags = (qjs::JS_EVAL_TYPE_GLOBAL | qjs::JS_EVAL_FLAG_COMPILE_ONLY) as i32;
        let f = qjs::JS_Eval(c, src.as_ptr().cast(), (src.len() - 1) as _, c"solver.js".as_ptr(), flags);
        if qjs::JS_IsException(f) {
            return Err(js_err(&ctx, rquickjs::Error::Exception));
        }
        let mut len = 0;
        let flags = (qjs::JS_WRITE_OBJ_BYTECODE | qjs::JS_WRITE_OBJ_STRIP_SOURCE | qjs::JS_WRITE_OBJ_STRIP_DEBUG) as i32;
        let buf = qjs::JS_WriteObject(c, &mut len, f, flags);
        qjs::JS_FreeValue(c, f);
        anyhow::ensure!(!buf.is_null(), "js: couldn't write bytecode");
        let out = std::slice::from_raw_parts(buf, len as usize).to_vec();
        qjs::js_free(c, buf.cast());
        Ok(out)
    })
}

/// Run bytecode from `compile` in `ctx`.
fn run_bytecode(ctx: &rquickjs::Ctx, bc: &[u8]) -> anyhow::Result<()> {
    unsafe {
        let c = ctx.as_raw().as_ptr();
        let f = qjs::JS_ReadObject(c, bc.as_ptr(), bc.len() as _, qjs::JS_READ_OBJ_BYTECODE as i32);
        if qjs::JS_IsException(f) {
            return Err(js_err(ctx, rquickjs::Error::Exception));
        }
        // Consumes `f`.
        let r = qjs::JS_EvalFunction(c, f);
        if qjs::JS_IsException(r) {
            return Err(js_err(ctx, rquickjs::Error::Exception));
        }
        qjs::JS_FreeValue(c, r);
    }
    Ok(())
}

fn solve(ctx: &Context, n: Option<String>, sig: Option<String>) -> anyhow::Result<(Option<String>, Option<String>)> {
    ctx.with(|ctx| {
        let run = |kind: &str, input: Option<String>| -> anyhow::Result<Option<String>> {
            let Some(input) = input else { return Ok(None) };
            let src = format!("_r.{kind}({})", serde_json::to_string(&input)?);
            let out: String = ctx.eval(src).map_err(|e| js_err(&ctx, e))?;
            Ok(Some(out))
        };
        Ok((run("n", n)?, run("sig", sig)?))
    })
}

/// `player\/5203c085\/` in iframe_api's script.
fn player_id(iframe: &str) -> Option<String> {
    iframe.match_indices("player").find_map(|(i, _)| {
        let rest = iframe[i + 6..].trim_start_matches(['\\', '/']);
        let id = rest.get(..8)?;
        (id.bytes().all(|b| b.is_ascii_hexdigit()) && rest[8..].starts_with(['\\', '/'])).then(|| id.to_owned())
    })
}

/// `signatureTimestamp:20732` (or `sts:20732`; the TV script's is 8 digits, `20802001`)
/// in the player script.
fn signature_timestamp(base: &str) -> Option<u32> {
    ["signatureTimestamp", "sts"].iter().find_map(|key| {
        base.match_indices(key).find_map(|(i, _)| {
            let rest = base[i + key.len()..].trim_start().strip_prefix(':')?.trim_start();
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            (5..=8).contains(&digits.len()).then(|| digits.parse().ok()).flatten()
        })
    })
}

