//! The browser preview's renderer: the export's own scene and frame plan, compiled to
//! WebAssembly and driven by `web/js/app/wasm-preview.js`.
//!
//! The page builds a preview from the project (as the export request sends it), supplies what
//! moves (video frames, already scaled and blurred by the browser) and asks for the picture at
//! any moment. Fonts come from the studio on demand: the registry first (`fonts_init`), then
//! each file the renderer asks for (`fonts_missing` / `fonts_provide`).
//!
//! The C ABI is deliberately small (no wasm-bindgen): byte buffers are allocated with `alloc`,
//! JSON / pixels come back through `out_ptr` / `out_len` or a returned pointer.

use std::cell::RefCell;
use std::path::PathBuf;

use serde_json::{json, Value};
use songcut_core::themes::{contrast, portrait};
use songcut_core::{canvas_size, py, theme_of};
use songcut_render::compose::Frame;
use songcut_render::layers::ambient_blur;
use songcut_render::plan::{Backdrop, Build, Inputs, Plan, Scratch};
use songcut_render::scene::{self, Scene, SceneOptions};
use songcut_render::{ass, fonts};

/// Preview frames per second for the plan (only matters for the 5-per-second contrast index).
const FPS: u32 = 30;

/// What the page must supply each frame: a video frame drawn into width x height.
#[derive(Clone, Debug, PartialEq)]
pub struct Need {
    pub role: Role,
    pub width: usize,
    pub height: usize,
    /// Gaussian blur (CSS `blur()` radius = sigma) after scaling.
    pub blur: f64,
    /// Where to draw the video in that canvas (x, y, width, height); `None` = fill (cover-fit).
    pub rect: Option<[f64; 4]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// 流光播放器 + video: the half-size ambient light.
    Ambient = 0,
    /// 沉浸歌词 + video: the half-size backdrop.
    Backdrop = 1,
    /// The dynamic background video, canvas size.
    Background = 2,
    /// The cover's video pixels, cover-box size.
    Cover = 3,
}

impl Role {
    fn name(self) -> &'static str {
        match self {
            Role::Ambient => "ambient",
            Role::Backdrop => "backdrop",
            Role::Background => "background",
            Role::Cover => "cover",
        }
    }

    fn from_id(id: u32) -> Option<Role> {
        [Role::Ambient, Role::Backdrop, Role::Background, Role::Cover].into_iter().find(|role| *role as u32 == id)
    }
}

/// Preview settings besides the project (the export request's other fields).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Options {
    pub duration: f64,
    pub use_video: bool,
    pub background_video: bool,
    /// The video's placement in the 643 px cover editor (dx, dy, dw, dh).
    pub placement: Option<[f64; 4]>,
    /// The background's current brightness tone, 0 = light text .. 1 = dark text.
    pub contrast: Option<f64>,
}

impl Options {
    pub fn from_json(value: &Value) -> Options {
        let number = |key: &str| value.get(key).and_then(py::float);
        let placement = value.get("placement").and_then(|p| {
            let get = |key: &str| p.get(key).and_then(py::float);
            Some([get("dx")?, get("dy")?, get("dw")?, get("dh")?])
        });
        Options {
            duration: number("duration").filter(|d| d.is_finite() && *d > 0.0).unwrap_or(1.0),
            use_video: value.get("useVideo") == Some(&Value::Bool(true)),
            background_video: value.get("backgroundVideo") == Some(&Value::Bool(true)),
            placement,
            contrast: number("contrast").filter(|c| c.is_finite()).map(|c| c.clamp(0.0, 1.0)),
        }
    }
}

/// One preview: the scene, its plan, the inputs and what the page must supply.
pub struct Preview {
    pub scene: Scene,
    pub plan: Plan,
    pub needs: Vec<Need>,
    pub inputs: Inputs,
    project: Value,
    duration: f64,
    /// The lyrics' tone when their colours follow the background (flow / vinyl with a
    /// dynamic background), else `None`.
    lyrics_tone: Option<f64>,
    immersive_field: bool,
    scratch: Scratch,
    rgba: Vec<u8>,
}

impl Preview {
    pub fn new(project: &Value, options: &Options) -> Preview {
        let theme = theme_of(project);
        let (canvas_w, canvas_h) = canvas_size(theme);
        // Contrast-adaptive groups follow the dynamic background, like the export.
        let adaptive_theme = matches!(theme, "flow-player" | "vinyl-player") && options.background_video;
        let layout = songcut_core::normalize_layout(project);
        let mut groups = Vec::new();
        if adaptive_theme {
            for group in ["info", "progress", "controls", "footer"] {
                if layout.get(group).is_some_and(|t| t.visible) {
                    groups.push(group.to_string());
                }
            }
        }
        let tone = options.contrast.unwrap_or(0.0);
        let samples = (options.duration * 5.0).ceil() as usize + 2;
        let scene = scene::build_scene(
            project,
            &SceneOptions {
                duration: options.duration,
                use_video: options.use_video,
                background_video: options.background_video,
                contrast: adaptive_theme.then(|| vec![tone; samples]),
                adaptive_groups: groups.clone(),
            },
        );
        let timelines: Vec<(String, Vec<f64>)> = groups.iter().map(|g| (g.clone(), vec![tone])).collect();
        let mut plan = Plan::from_scene(&scene, project, FPS, options.duration, &timelines);
        let mut needs = Vec::new();
        let mut immersive_field = false;
        if options.background_video && adaptive_theme {
            needs.push(Need {
                role: Role::Background,
                width: canvas_w as usize,
                height: canvas_h as usize,
                blur: contrast::background_blur(project),
                rect: None,
            });
        } else if theme == "flow-player" && options.use_video {
            needs.push(Need {
                role: Role::Ambient,
                width: 960,
                height: 540,
                blur: ambient_blur(project) / 2.0,
                rect: None,
            });
            plan.build = Build::Ambient(scene.background.clone());
        } else if let Some(settings) = scene.immersive.as_ref() {
            immersive_field = true;
            let backdrop = if settings.video_backdrop {
                needs.push(Need {
                    role: Role::Backdrop,
                    width: (canvas_w / 2) as usize,
                    height: (canvas_h / 2) as usize,
                    blur: settings.backdrop_blur as f64 / 2.0,
                    rect: None,
                });
                Backdrop::Video { shade: portrait::FLUID_SHADE, alpha: (0.45f64 * 255.0).round() as u8 }
            } else if settings.backdrop {
                Backdrop::Still(scene.background.clone())
            } else {
                Backdrop::None
            };
            plan.build = Build::Fluid(backdrop);
        }
        if scene.dynamic_cover && options.use_video {
            if let Some(((_, _, width, height), _)) = scene.cover_box {
                // export::build_command: the 643 px square crop of the placed video, scaled to
                // the larger side, then the centre width x height.
                let [dx, dy, dw, dh] = options.placement.unwrap_or([0.0, 0.0, 643.0, 643.0]);
                let round = |v: f64| v.round_ties_even();
                let (w, h) = (round(dw).max(643.0), round(dh).max(643.0));
                let cx = (w - 643.0).min(round(-dx).max(0.0));
                let cy = (h - 643.0).min(round(-dy).max(0.0));
                let side = width.max(height) as f64;
                let k = side / 643.0;
                let left = ((side - width as f64) / 2.0).floor();
                let top = ((side - height as f64) / 2.0).floor();
                needs.push(Need {
                    role: Role::Cover,
                    width: width.max(1) as usize,
                    height: height.max(1) as usize,
                    blur: 0.0,
                    rect: Some([-cx * k - left, -cy * k - top, w * k, h * k]),
                });
            }
        }
        let width = plan.width;
        let height = plan.height;
        Preview {
            scene,
            plan,
            needs,
            inputs: Inputs::default(),
            project: project.clone(),
            duration: options.duration,
            lyrics_tone: adaptive_theme.then_some(tone),
            immersive_field,
            scratch: Scratch::default(),
            rgba: vec![0; width * height * 4],
        }
    }

    /// The live brightness tones of the contrast-adaptive elements (`{"info": 0.3, ...}`,
    /// 0 = light text, 1 = dark), sampled by the page from the playing background.
    pub fn set_contrast(&mut self, tones: &Value) {
        let Some(tones) = tones.as_object() else { return };
        for (group, tone) in tones {
            let Some(tone) = py::float(tone).filter(|t| t.is_finite()).map(|t| t.clamp(0.0, 1.0)) else { continue };
            if group == "lyrics" {
                // Re-colour the lyrics only when the colour visibly changes.
                if self.lyrics_tone.is_some_and(|current| (current - tone).abs() >= 1.0 / 255.0) {
                    let samples = vec![tone; (self.duration * 5.0).ceil() as usize + 2];
                    let text = ass::ass_text(&self.project, self.duration, ass::Only::Lyrics, Some(&samples));
                    self.plan.set_lyrics(&text);
                    self.lyrics_tone = Some(tone);
                }
            } else {
                self.plan.set_tone(group, tone);
            }
        }
    }

    /// Where the picture sits (for dragging / zooming it in the page): the cover's box in
    /// canvas pixels before the free layout moves it; round covers also give centre and radius.
    pub fn frame_json(&self) -> Value {
        let layout = songcut_core::normalize_layout(&self.project);
        let ((x, y, width, height), radius) = scene::cover_box(theme_of(&self.project), &layout);
        let mut frame = json!({"x": x, "y": y, "width": width, "height": height, "size": width.max(height)});
        if radius < 0 {
            frame["cx"] = json!(x as f64 + width as f64 / 2.0);
            frame["cy"] = json!(y as f64 + height as f64 / 2.0);
            frame["radius"] = json!(width as f64 / 2.0);
        }
        frame
    }

    pub fn needs_json(&self) -> Value {
        Value::Array(
            self.needs
                .iter()
                .map(|need| {
                    json!({"role": need.role.name(), "id": need.role as u32, "width": need.width,
                        "height": need.height, "blur": need.blur, "rect": need.rect})
                })
                .collect(),
        )
    }

    /// A frame for `role`, as straight RGBA from the page (alpha ignored).
    pub fn set_input(&mut self, role: Role, rgba: &[u8], width: usize, height: usize) {
        if rgba.len() < width * height * 4 {
            return;
        }
        let rgb: Vec<u8> =
            rgba[..width * height * 4].as_chunks::<4>().0.iter().flat_map(|px| [px[0], px[1], px[2]]).collect();
        match role {
            Role::Cover => self.inputs.cover = Some(rgb),
            Role::Backdrop => self.inputs.backdrop = Some(Frame { width, height, data: rgb, deep: false }),
            Role::Ambient | Role::Background => {
                self.inputs.base = Some(Frame { width, height, data: rgb, deep: false });
            }
        }
    }

    /// The picture at `seconds`, as RGBA for the canvas.
    pub fn render(&mut self, seconds: f64) -> &[u8] {
        if self.immersive_field {
            if let Some(settings) = &self.scene.immersive {
                self.inputs.base = Some(settings.field(seconds));
            }
        }
        // A missing moving input (the video not decoded yet) leaves the still background.
        let missing = self.needs.iter().any(|need| match need.role {
            Role::Ambient | Role::Background => self.inputs.base.is_none(),
            Role::Backdrop => self.inputs.backdrop.is_none(),
            Role::Cover => false,
        });
        let frame = if missing {
            let fallback = Inputs {
                cover: self.inputs.cover.clone(),
                base: if self.immersive_field { self.inputs.base.clone() } else { None },
                backdrop: None,
            };
            self.plan.render_at(seconds, &fallback, &mut self.scratch)
        } else {
            self.plan.render_at(seconds, &self.inputs, &mut self.scratch)
        };
        let step = if frame.deep { 6 } else { 3 };
        for (out, px) in self.rgba.as_chunks_mut::<4>().0.iter_mut().zip(frame.data.chunks_exact(step)) {
            if frame.deep {
                for c in 0..3 {
                    out[c] = ((u32::from(u16::from_le_bytes([px[2 * c], px[2 * c + 1]])) + 128) / 257) as u8;
                }
            } else {
                out[..3].copy_from_slice(px);
            }
            out[3] = 255;
        }
        &self.rgba
    }
}

// ---- C ABI ---------------------------------------------------------------------------------

thread_local! {
    static PREVIEW: RefCell<Option<Preview>> = const { RefCell::new(None) };
    static OUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn set_out(bytes: Vec<u8>) -> u32 {
    let len = bytes.len() as u32;
    OUT.with(|out| *out.borrow_mut() = bytes);
    len
}

/// # Safety
/// `ptr` must point to `len` readable bytes (allocated with `alloc`).
unsafe fn bytes<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
    if ptr.is_null() || len == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(ptr, len)
    }
}

/// # Safety
/// As [`bytes`].
unsafe fn json_arg(ptr: *const u8, len: usize) -> Value {
    serde_json::from_slice(bytes(ptr, len)).unwrap_or(Value::Null)
}

#[no_mangle]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    let mut buffer = Vec::<u8>::with_capacity(len.max(1));
    let ptr = buffer.as_mut_ptr();
    std::mem::forget(buffer);
    ptr
}

/// # Safety
/// `ptr` / `len` must come from `alloc`, once.
#[no_mangle]
pub unsafe extern "C" fn dealloc(ptr: *mut u8, len: usize) {
    if !ptr.is_null() {
        drop(Vec::from_raw_parts(ptr, 0, len.max(1)));
    }
}

#[no_mangle]
pub extern "C" fn out_ptr() -> *const u8 {
    OUT.with(|out| out.borrow().as_ptr())
}

/// The studio's font registry (`/api/font-registry`). Returns 1 when taken.
///
/// # Safety
/// `ptr` / `len`: JSON bytes from `alloc`.
#[no_mangle]
pub unsafe extern "C" fn fonts_init(ptr: *const u8, len: usize) -> u32 {
    u32::from(fonts::init_remote(&json_arg(ptr, len)))
}

/// A font file's bytes; `data` (from `alloc`, `data_len` bytes) is taken over.
///
/// # Safety
/// The pointers come from `alloc`; `data` is not used by the caller afterwards.
#[no_mangle]
pub unsafe extern "C" fn fonts_provide(path: *const u8, path_len: usize, data: *mut u8, data_len: usize) {
    let path = PathBuf::from(String::from_utf8_lossy(bytes(path, path_len)).into_owned());
    let data = if data.is_null() { Vec::new() } else { Vec::from_raw_parts(data, data_len, data_len.max(1)) };
    fonts::provide(&path, data);
}

/// Font files the renderer asked for and did not have (JSON array of paths in OUT).
#[no_mangle]
pub extern "C" fn fonts_missing() -> u32 {
    let missing: Vec<String> = fonts::take_missing().iter().map(|p| p.to_string_lossy().into_owned()).collect();
    set_out(serde_json::to_vec(&missing).unwrap_or_default())
}

/// Build the preview for a project and options (both JSON). OUT holds (returned length)
/// `{"width", "height", "needs", "frame"}`: the canvas size, the inputs the page must supply
/// and the picture's frame (see [`Preview::frame_json`]).
///
/// # Safety
/// JSON byte buffers from `alloc`.
#[no_mangle]
pub unsafe extern "C" fn preview_build(
    project: *const u8,
    project_len: usize,
    options: *const u8,
    options_len: usize,
) -> u32 {
    let project = json_arg(project, project_len);
    let options = Options::from_json(&json_arg(options, options_len));
    let preview = Preview::new(&project, &options);
    let len = set_out(
        serde_json::to_vec(&json!({"width": preview.plan.width, "height": preview.plan.height,
            "needs": preview.needs_json(), "frame": preview.frame_json()}))
        .unwrap_or_default(),
    );
    PREVIEW.with(|cell| *cell.borrow_mut() = Some(preview));
    len
}

/// Supply a moving input (RGBA, `width` x `height`) for role `id` (see `Role`).
///
/// # Safety
/// `rgba` points to width * height * 4 bytes.
#[no_mangle]
pub unsafe extern "C" fn preview_set_input(id: u32, rgba: *const u8, width: usize, height: usize) {
    let Some(role) = Role::from_id(id) else { return };
    let pixels = bytes(rgba, width * height * 4);
    PREVIEW.with(|cell| {
        if let Some(preview) = cell.borrow_mut().as_mut() {
            preview.set_input(role, pixels, width, height);
        }
    });
}

/// The live contrast tones (JSON object, see [`Preview::set_contrast`]).
///
/// # Safety
/// JSON bytes from `alloc`.
#[no_mangle]
pub unsafe extern "C" fn preview_set_contrast(tones: *const u8, len: usize) {
    let tones = json_arg(tones, len);
    PREVIEW.with(|cell| {
        if let Some(preview) = cell.borrow_mut().as_mut() {
            preview.set_contrast(&tones);
        }
    });
}

/// Draw the moment `seconds`; returns the RGBA frame (canvas size) or null without a preview.
#[no_mangle]
pub extern "C" fn preview_render(seconds: f64) -> *const u8 {
    PREVIEW.with(|cell| match cell.borrow_mut().as_mut() {
        Some(preview) => preview.render(seconds).as_ptr(),
        None => std::ptr::null(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(theme: &str) -> Value {
        json!({"theme": theme, "title": "预览", "artist": "歌手",
            "lyrics": [{"time": "00:00.00", "text": "第一句"}, {"time": "00:01.00", "text": "第二句"}]})
    }

    #[test]
    fn previews_need_what_moves() {
        let still = Preview::new(&project("vinyl-player"), &Options { duration: 2.0, ..Default::default() });
        assert!(still.needs.is_empty());
        let video = Options { duration: 2.0, use_video: true, ..Default::default() };
        let flow = Preview::new(&project("flow-player"), &video);
        let roles: Vec<Role> = flow.needs.iter().map(|need| need.role).collect();
        assert_eq!(roles, vec![Role::Ambient, Role::Cover]);
        let immersive = Preview::new(&project("immersive-lyrics"), &video);
        assert!(immersive.needs.iter().any(|need| need.role == Role::Backdrop));
    }

    #[test]
    fn contrast_follows_the_page() {
        let options = Options { duration: 2.0, background_video: true, ..Default::default() };
        let mut preview = Preview::new(&project("vinyl-player"), &options);
        assert!(!preview.plan.adaptive.is_empty());
        let light = preview.render(0.5).to_vec();
        preview.set_contrast(&json!({"info": 1.0, "lyrics": 1.0}));
        let dark = preview.render(0.5).to_vec();
        // Title (info) and lyrics turn dark.
        let luma = |frame: &[u8], x0: usize, y0: usize, x1: usize, y1: usize| -> u64 {
            let mut sum = 0;
            for y in y0..y1 {
                for x in x0..x1 {
                    sum += u64::from(frame[(y * 1920 + x) * 4]);
                }
            }
            sum
        };
        assert!(luma(&dark, 1040, 110, 1740, 275) < luma(&light, 1040, 110, 1740, 275));
        assert!(luma(&dark, 1030, 296, 1760, 816) < luma(&light, 1030, 296, 1760, 816));
        let frame = preview.frame_json();
        assert_eq!((frame["cx"].as_f64(), frame["radius"].as_f64()), (Some(550.0), Some(150.0)));
    }

    #[test]
    fn frames_are_canvas_sized_rgba() {
        let mut preview = Preview::new(&project("immersive-lyrics"), &Options { duration: 2.0, ..Default::default() });
        let (width, height) = (preview.plan.width, preview.plan.height);
        let frame = preview.render(0.5).to_vec();
        assert_eq!((width, height), (1080, 1920));
        assert_eq!(frame.len(), width * height * 4);
        assert!(frame.as_chunks::<4>().0.iter().all(|px| px[3] == 255));
        // The colour field is not black.
        assert!(frame.as_chunks::<4>().0.iter().any(|px| px[0] > 20));
    }
}
