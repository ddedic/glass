//! Types shared by the platform capture/encode code and the server.

use std::sync::Arc;

use tokio::sync::broadcast;

/// Runs a change to the shared encoders' configuration: one at a time and in the order asked,
/// on a thread of their own (each may restart capture, which blocks on ScreenCaptureKit). A
/// job works out what's wanted when it runs, not when it was asked for, so the last to run has
/// the last word whatever came between. The codec, sharp text, sizes and frame rate all go
/// through here; a thread each, an older change could finish after a newer one.
pub fn reconfigure(job: impl FnOnce() + Send + 'static) {
    type Job = Box<dyn FnOnce() + Send>;
    static WORKER: std::sync::OnceLock<std::sync::mpsc::Sender<Job>> = std::sync::OnceLock::new();
    let worker = WORKER.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Job>();
        let _ = std::thread::Builder::new().name("glass-encoders".into()).spawn(move || {
            while let Ok(job) = rx.recv() {
                // One that panics mustn't take every later change with it.
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
            }
        });
        tx
    });
    let _ = worker.send(Box::new(job));
}

/// A capturable display. `id` is platform-specific (CGDirectDisplayID on macOS, the
/// portal stream index on Linux).
#[derive(Debug, Clone, serde::Serialize)]
pub struct DisplayInfo {
    pub id: u32,
    pub width: usize,
    pub height: usize,
    /// Position and size in the desktop's display arrangement (global points).
    pub x: f64,
    pub y: f64,
    pub points_width: f64,
    pub points_height: f64,
    pub main: bool,
    pub builtin: bool,
}

pub struct EncodedFrame {
    /// Display stream number, set by the stream that owns the encoder.
    pub stream: u8,
    /// Annex B H.264 with SPS/PPS before every keyframe.
    pub data: Vec<u8>,
    pub keyframe: bool,
    pub capture_us: u64,
    /// HEVC (Annex B, VPS/SPS/PPS before keyframes) instead of H.264.
    pub hevc: bool,
    /// Re-encodes a picture that hasn't changed (see `glass_proto::FLAG_REFRESH`).
    pub refresh: bool,
}

/// A window that can be streamed on its own (single-app streaming).
#[derive(Debug, Clone, serde::Serialize)]
pub struct WindowInfo {
    pub id: u32,
    pub app: String,
    pub title: String,
    /// Pixel size.
    pub width: usize,
    pub height: usize,
    /// Position and size on the desktop (global points), for input mapping.
    pub x: f64,
    pub y: f64,
    pub points_width: f64,
    pub points_height: f64,
}

/// Fixed-size PCM packets (see `glass_proto::audio_packet`), fanned out to sessions.
pub type AudioPackets = broadcast::Sender<Arc<Vec<u8>>>;

/// What to stream: one display (the main one when `None`) or every display.
#[derive(Debug, Clone, Copy)]
pub enum Layout {
    Single(Option<u32>),
    All,
    /// One window, by `WindowInfo::id`.
    Window(u32),
}

/// A source of encoded display streams (the platform capturer, or the test pattern).
pub trait VideoSource: Send + Sync {
    /// The displays being streamed; index = stream number.
    fn streams(&self) -> Vec<DisplayInfo>;
    /// Requests a keyframe on one stream, or all of them.
    fn request_keyframe(&self, stream: Option<u8>);
    /// Restarts capture with `layout`. May block.
    fn set_layout(&self, layout: Layout) -> anyhow::Result<Vec<DisplayInfo>>;
    /// Every capturable display. May block.
    fn displays(&self) -> anyhow::Result<Vec<DisplayInfo>>;
    /// Target bitrate for each stream, in bits per second (adaptive rate control).
    fn set_bitrate(&self, bps: u32);
    /// Re-shares the bitrate between displays (called every second).
    fn rebalance(&self) {}
    /// Restarts any capture that ended, e.g. when its display slept (called every second).
    /// May block.
    fn heal(&self) {}
    /// Encodes each stream at this width (`None` = native), from what viewers show.
    fn set_target_widths(&self, _widths: &[Option<u32>]) {}
    /// Frames per second viewers want (crate::refresh); capped by each display's refresh.
    fn set_max_fps(&self, _fps: u32) {}
    /// The colour profile of a stream's pictures when it isn't sRGB (Display P3), for
    /// tagging lossless pictures.
    fn icc(&self, _stream: u8) -> Option<std::sync::Arc<Vec<u8>>> {
        None
    }
    /// Can this source stream single windows?
    fn supports_windows(&self) -> bool {
        false
    }
    /// Windows that can be streamed on their own. May block.
    fn windows(&self) -> anyhow::Result<Vec<WindowInfo>> {
        Ok(Vec::new())
    }
    /// Encode in HEVC (`true`) or H.264; returns the codec now in use.
    fn set_hevc(&self, _hevc: bool) -> bool {
        false
    }
    /// The latest captured picture of stream `stream`, in full colour, for lossless refresh
    /// (`None` when it isn't captured in full colour). May block briefly.
    fn raw_frame(&self, _stream: u8) -> Option<std::sync::Arc<crate::lossless::RawFrame>> {
        None
    }
    /// Bumped each time stream `stream` captures a new picture.
    fn frame_generation(&self, _stream: u8) -> Option<u64> {
        None
    }
    /// A picture of display `id` (by `DisplayInfo::id`), shown or not, at most `max` pixels
    /// (aspect kept): display previews and agents' screenshots. May block. `None` when
    /// there's none (yet).
    fn picture(&self, _id: u32, _max: [u32; 2]) -> Option<crate::lossless::RawFrame> {
        None
    }
    /// Makes sure display `id`'s changes reach `crate::damage` (an agent is waiting on it),
    /// starting a capture of it if none runs; `false` when this source can't, and pictures
    /// of it are compared instead. Called on each look; may block.
    fn track_damage(&self, _id: u32) -> bool {
        false
    }
    /// Capture in full colour (BGRA), so `raw_frame` has pictures to send losslessly.
    fn set_full_colour(&self, _on: bool) {}
    /// Draw the pointer into the picture (`crate::cursor` decides), or leave it out.
    fn set_cursor_baked(&self, _on: bool) {}
    /// Can this source provide raw frames at all?
    fn supports_lossless(&self) -> bool {
        false
    }
    /// Sharp text: HEVC 4:2:2 instead of 4:2:0 while HEVC is on; returns whether it's in use.
    fn set_rext(&self, _on: bool) -> bool {
        false
    }
    /// Can this source encode HEVC 4:2:2 (Range Extensions)?
    fn supports_rext(&self) -> bool {
        false
    }
    /// Can this source encode HEVC at all?
    fn supports_hevc(&self) -> bool {
        false
    }
    /// Nobody needs pictures ([`hold_capture`]): stop capturing, keeping the layout to come
    /// back to. `streams` and `set_layout` still describe it. May block.
    fn suspend(&self) {}
    /// Someone needs pictures again: capture the layout last asked for. May block.
    fn resume(&self) {}
    /// Does `suspend` really stop capture? (Then nothing captures until a first hold.)
    fn suspends(&self) -> bool {
        false
    }
}

/// Viewers and recordings that need the screen captured right now.
static DEMAND: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// How long capture outlives the last hold: a page reloading, or a viewer reconnecting, gets
/// its picture at once.
const LINGER: std::time::Duration = std::time::Duration::from_secs(10);

/// Keeps the screen captured until dropped. Without one nothing captures: on macOS, DRM
/// video (Netflix, Prime Video) goes black while any app captures the screen, so a host
/// nobody is viewing mustn't.
pub struct CaptureHold(Arc<dyn VideoSource>);

pub fn hold_capture(video: Arc<dyn VideoSource>) -> CaptureHold {
    if DEMAND.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
        settle(video.clone());
    }
    CaptureHold(video)
}

impl Drop for CaptureHold {
    fn drop(&mut self) {
        if DEMAND.fetch_sub(1, std::sync::atomic::Ordering::SeqCst) != 1 {
            return;
        }
        let video = self.0.clone();
        let later = video.clone();
        let spawned = std::thread::Builder::new().name("glass-capture-linger".into()).spawn(move || {
            std::thread::sleep(LINGER);
            settle(later);
        });
        if spawned.is_err() {
            settle(video);
        }
    }
}

/// Captures, or stops, as holds want when it runs (after earlier encoder changes).
fn settle(video: Arc<dyn VideoSource>) {
    reconfigure(move || {
        if DEMAND.load(std::sync::atomic::Ordering::SeqCst) > 0 {
            video.resume();
            crate::status::set_idle(false);
        } else {
            video.suspend();
            crate::status::set_idle(video.suspends());
        }
    });
}

/// Where client input goes (the platform injector, or a recorder in tests).
pub trait InputSink: Send {
    fn handle(&mut self, ev: glass_proto::InputEvent);
    /// Pastes the host clipboard (the platform's paste shortcut).
    fn paste(&mut self);
    /// Releases anything still held, e.g. when a client disconnects mid-drag.
    fn release_all(&mut self);
    /// Retargets absolute mouse coordinates to the streamed displays.
    fn set_displays(&mut self, displays: &[u32]);
    /// Maps absolute coordinates on stream 0 to this rectangle of the desktop (global
    /// points) instead of a display: a streamed window. `None` goes back to displays.
    fn set_window_rect(&mut self, _rect: Option<[f64; 4]>) {}
    /// Moves the pointer to `x`, `y` (0..1) of display `display`, streamed or not (agents).
    fn move_on_display(&mut self, display: u32, x: f32, y: f32);
    /// Types `text` as is, any characters; `false` when this sink can't (the caller then
    /// presses keys for it). Linux can't: uinput sends key codes through the desktop's own
    /// keyboard layout, with no way to type a character the layout lacks (no XTest on
    /// Wayland, and Glass doesn't drive the RemoteDesktop portal, which takes keysyms), so
    /// only characters on a US keyboard are typed there.
    fn type_text(&mut self, _text: &str) -> bool {
        false
    }
}

/// The host clipboard: text, and where the platform allows, rich text and images.
pub trait Clipboard: Send + Sync {
    fn set_text(&self, text: &str);
    /// Text, HTML and an image together (what a viewer copied).
    fn set(&self, clip: &crate::clip::Clip) {
        self.set_text(&clip.text);
    }
    /// The clipboard's image as PNG, if it holds one.
    fn image_png(&self) -> Option<Vec<u8>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex, mpsc};

    use super::reconfigure;

    #[test]
    fn changes_run_in_order_and_outlive_a_panic() {
        let ran = Arc::new(Mutex::new(Vec::new()));
        let started = ran.clone();
        // Slow first: a later one doesn't overtake it.
        reconfigure(move || {
            std::thread::sleep(std::time::Duration::from_millis(30));
            started.lock().unwrap().push(1);
        });
        let second = ran.clone();
        reconfigure(move || second.lock().unwrap().push(2));
        reconfigure(|| panic!("this job fails; the worker doesn't"));
        let (tx, rx) = mpsc::channel();
        let third = ran.clone();
        reconfigure(move || {
            third.lock().unwrap().push(3);
            let _ = tx.send(());
        });
        rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        assert_eq!(*ran.lock().unwrap(), [1, 2, 3]);
    }
}

/// Frames after which a still moment takes the periodic keyframe early: half the 900 the
/// hardware encoders allow between keyframes (they're held to that because some decoders,
/// Safari's, fail when H.264's frame counter wraps). At 120 fps the limit comes every 7.5 s,
/// and a keyframe in the middle of motion is a stall of its size on a slow link; on a still
/// screen nobody sees it.
// The Linux and Windows encode loops use it (the Mac's capture has its own).
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub const EARLY_KEY_FRAMES: u32 = 450;
/// Still this long, the screen counts as still for that.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub const STILL_FOR: std::time::Duration = std::time::Duration::from_millis(150);

/// Whether to send a keyframe now: one is due soon (`since_key` frames since the last), the
/// screen has been still for `still_for`, and nothing is on its way to a viewer
/// (crate::flow::idle), so it queues ahead of nothing.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub fn early_keyframe(since_key: u32, still_for: std::time::Duration, link_idle: bool) -> bool {
    since_key >= EARLY_KEY_FRAMES && still_for >= STILL_FOR && link_idle
}

#[cfg(test)]
mod early_key_tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_due_keyframe_waits_for_a_still_screen_and_an_idle_link() {
        let still = Duration::from_millis(200);
        assert!(early_keyframe(450, still, true));
        assert!(!early_keyframe(449, still, true), "not due yet");
        assert!(!early_keyframe(800, Duration::from_millis(50), true), "still moving");
        assert!(!early_keyframe(800, still, false), "a frame is still on its way");
    }
}
