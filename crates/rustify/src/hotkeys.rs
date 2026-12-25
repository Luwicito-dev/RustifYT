//! Shortcuts that work while another program is in front. Only Windows.
use super::*;

/// The keys held with the others, by `Extras.hotkeys`.
pub const HELD: [&str; 4] = ["No", "Ctrl + Alt", "Ctrl + Alt + Mayús", "Ctrl + Mayús"];
pub const HELP: &str = "Con Espacio, pausar. ← y →, cambiar de canción. ↑ y ↓, volumen. L, me gusta. M, mini reproductor.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Do {
    Toggle,
    Next,
    Previous,
    Louder,
    Quieter,
    Like,
    Mini,
}

/// They're free again when it's dropped.
pub struct Hotkeys {
    held: usize,
    /// How many belong to another program.
    pub taken: usize,
    pressed: mpsc::Receiver<Do>,
    #[cfg(windows)]
    thread: u32,
    #[cfg(windows)]
    join: Option<std::thread::JoinHandle<()>>,
}

impl Desk {
    pub fn hotkeys_tick(&mut self, ctx: &mut Context) {
        let held = self.extra.hotkeys.min(HELD.len() - 1);
        if self.hotkeys.as_ref().map_or(0, |h| h.held) != held {
            self.hotkeys = None;
            self.hotkeys = (held > 0).then(|| start(held, ctx.waker())).flatten();
        }
        let Some(h) = &self.hotkeys else { return };
        let asked: Vec<Do> = h.pressed.try_iter().collect();
        for what in asked {
            match what {
                Do::Toggle => self.toggle(),
                Do::Next => self.skip(1),
                Do::Previous => self.skip(-1),
                Do::Louder | Do::Quieter => {
                    let step = if what == Do::Louder { 0.05 } else { -0.05 };
                    self.set_volume_active((self.audio.volume + step).clamp(0., 1.));
                }
                Do::Like => {
                    if let Some(t) = self.audio.now_playing.clone().filter(|t| t.narration.is_none()) {
                        self.heart_pressed(ctx, &t);
                    }
                }
                Do::Mini => self.toggle_float(floats::Kind::Mini),
            }
        }
    }
}

#[cfg(not(windows))]
fn start(_: usize, _: Option<rust_glass::context::Waker>) -> Option<Hotkeys> {
    None
}

/// They come as messages to the thread that asked for them, so they have one of their own.
#[cfg(windows)]
fn start(held: usize, waker: Option<rust_glass::context::Waker>) -> Option<Hotkeys> {
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, PeekMessageW, MSG, PM_NOREMOVE, WM_HOTKEY};
    const KEYS: [(Do, VIRTUAL_KEY); 7] = [
        (Do::Toggle, VK_SPACE),
        (Do::Next, VK_RIGHT),
        (Do::Previous, VK_LEFT),
        (Do::Louder, VK_UP),
        (Do::Quieter, VK_DOWN),
        (Do::Like, VK_L),
        (Do::Mini, VK_M),
    ];
    let mods = [MOD_CONTROL | MOD_ALT, MOD_CONTROL | MOD_ALT | MOD_SHIFT, MOD_CONTROL | MOD_SHIFT][held - 1];
    let (tx, pressed) = mpsc::channel();
    let (ready, told) = mpsc::channel();
    let work = move || unsafe {
        let mut msg = MSG::default();
        // This makes its queue, which has to be there before anyone writes to it.
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        let mut taken = 0;
        for (id, (what, key)) in KEYS.iter().enumerate() {
            // The volume goes on while it's held.
            let once = if matches!(what, Do::Louder | Do::Quieter) { HOT_KEY_MODIFIERS(0) } else { MOD_NOREPEAT };
            taken += RegisterHotKey(None, id as i32, mods | once, key.0 as u32).is_err() as usize;
        }
        let _ = ready.send((GetCurrentThreadId(), taken));
        // 0 is the end, and -1 a failure.
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let Some((what, _)) = KEYS.get(msg.wParam.0).filter(|_| msg.message == WM_HOTKEY) else { continue };
            if tx.send(*what).is_err() {
                break;
            }
            if let Some(w) = &waker {
                w.wake();
            }
        }
        for id in 0..KEYS.len() {
            let _ = UnregisterHotKey(None, id as i32);
        }
    };
    let join = std::thread::Builder::new().name("hotkeys".into()).spawn(work).ok()?;
    let (thread, taken) = told.recv().ok()?;
    Some(Hotkeys { held, taken, pressed, thread, join: Some(join) })
}

#[cfg(windows)]
impl Drop for Hotkeys {
    fn drop(&mut self) {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};
        let told = unsafe { PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
        // Waited for, so they're free if they're asked for again at once.
        if let (Ok(()), Some(join)) = (told, self.join.take()) {
            let _ = join.join();
        }
    }
}
