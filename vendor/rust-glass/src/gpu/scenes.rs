//! The moving backdrops, each in a pipeline of its own.
//!
//! All of them in one shader took half a minute to compile, and the window was frozen
//! meanwhile. Here each one is compiled apart, the first time that it is drawn, and never on
//! the thread of the window. Until it is ready there is just nothing in its place.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, OnceLock};

/// How many are compiled at once.
const HANDS: usize = 3;
static BUSY: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());

struct Base {
    device: wgpu::Device,
    layout: wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    writes: wgpu::ColorWrites,
}

struct One {
    pipe: Arc<OnceLock<wgpu::RenderPipeline>>,
    /// It was ready in a frame before.
    seen: bool,
}

pub(super) struct Scenes {
    base: Arc<Base>,
    all: HashMap<u32, One>,
    /// Draws nothing until they are ready, for pictures that must be complete.
    pub wait: bool,
}

/// The shader with only what `kind` draws.
fn source(kind: u32) -> String {
    let all = include_str!("scene.wgsl").replace("\r\n", "\n");
    let (head, rest) = all.split_once("    switch kind {\n").expect("the switch of the scenes");
    let (cases, tail) = rest.split_once("\n    }\n").expect("the end of the switch");
    let own = format!("case {kind} {{");
    let mut parts = cases.split("\n        case ").flat_map(|p| p.split("\n        default "));
    let last = cases.rfind("\n        default ").map(|at| &cases[at + 17..]);
    let body = parts
        .find_map(|p| {
            let p = p.trim_start().strip_prefix("case ").unwrap_or(p);
            p.strip_prefix(own.trim_start_matches("case ").trim_end_matches('{')).map(str::to_owned)
        })
        .or_else(|| last.map(str::to_owned))
        .expect("a scene");
    let head = head.replace("let kind = i32(s.pad) % 256;", &format!("let kind = {kind};"));
    format!(
        "{}\n{}\n{head}    switch kind {{\n        default {body}\n    }}\n{tail}",
        include_str!("common.wgsl"),
        include_str!("shape.wgsl"),
    )
}

fn compile(b: &Base, kind: u32) -> wgpu::RenderPipeline {
    let d = wgpu::ShaderModuleDescriptor {
        label: Some("scene"),
        source: wgpu::ShaderSource::Wgsl(source(kind).into()),
    };
    let mut checks = wgpu::ShaderRuntimeChecks::checked();
    checks.force_loop_bounding = false;
    // SAFETY: these are our own shaders and all their loops end. Bounds are still checked.
    let m = unsafe { b.device.create_shader_module_trusted(d, checks) };
    b.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("scene"),
        layout: Some(&b.layout),
        vertex: wgpu::VertexState {
            module: &m,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleStrip,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &m,
            entry_point: Some("fs_scene"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: b.format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: b.writes,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

impl Scenes {
    pub fn new(
        device: wgpu::Device,
        layout: wgpu::PipelineLayout,
        format: wgpu::TextureFormat,
        writes: wgpu::ColorWrites,
    ) -> Self {
        Self { base: Arc::new(Base { device, layout, format, writes }), all: HashMap::new(), wait: false }
    }

    /// Starts what `kind` needs, if it's new. Returns true the first time that it is found ready.
    pub fn want(&mut self, kind: u32) -> bool {
        let one = self.all.entry(kind).or_insert_with(|| {
            let pipe = Arc::new(OnceLock::new());
            if self.wait {
                let _ = pipe.set(compile(&self.base, kind));
            } else {
                let (base, into) = (self.base.clone(), pipe.clone());
                std::thread::spawn(move || {
                    let (busy, free) = &BUSY;
                    let mut n = busy.lock().unwrap_or_else(|e| e.into_inner());
                    while *n >= HANDS {
                        n = free.wait(n).unwrap_or_else(|e| e.into_inner());
                    }
                    *n += 1;
                    drop(n);
                    let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| compile(&base, kind)));
                    *busy.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
                    free.notify_one();
                    if let Ok(made) = made {
                        let _ = into.set(made);
                    }
                });
            }
            One { pipe, seen: false }
        });
        let new = !one.seen && one.pipe.get().is_some();
        one.seen |= new;
        new
    }

    pub fn get(&self, kind: u32) -> Option<&wgpu::RenderPipeline> {
        self.all.get(&kind)?.pipe.get()
    }

    /// One became ready after the last frame.
    pub fn arrived(&self) -> bool {
        self.all.values().any(|o| !o.seen && o.pipe.get().is_some())
    }

    /// Some are still being compiled. One that failed has nobody left to finish it.
    pub fn pending(&self) -> bool {
        self.all.values().any(|o| o.pipe.get().is_none() && Arc::strong_count(&o.pipe) > 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_scene_keeps_only_its_own_case() {
        let mut seen = std::collections::HashSet::new();
        for kind in 0..55 {
            let s = source(kind);
            assert_eq!(s.matches("switch kind {").count(), 1);
            let at = s.find("switch kind {").unwrap();
            assert!(!s[at..].contains("\n        case "), "{kind}");
            assert!(seen.insert(s[at..].to_owned()), "{kind} is the same as another");
        }
    }

    /// `cargo test --release scenes_compile -- --ignored --nocapture`, with LOCALAPPDATA in an
    /// empty folder: the time that a computer needs the first time it opens the program.
    #[test]
    #[ignore = "compiles every shader on a GPU"]
    fn scenes_compile() {
        let gpu = super::super::Gpu::new(super::super::Gpu::instance_for(wgpu::Backends::PRIMARY & !wgpu::Backends::VULKAN), None, true).unwrap();
        let t = std::time::Instant::now();
        let r = super::super::Renderer::new(&gpu, wgpu::TextureFormat::Rgba8Unorm);
        eprintln!("window {:.2} s", t.elapsed().as_secs_f32());
        for kind in 0..55 {
            let t = std::time::Instant::now();
            compile(&r.scenes.base, kind);
            let took = t.elapsed().as_secs_f32();
            eprintln!("scene {kind} {took:.2} s");
        }
    }
}
