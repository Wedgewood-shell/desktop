use std::ffi::{c_int, c_uint, c_void};
use std::process::{Command, Stdio};
use std::sync::{mpsc, OnceLock};

use input::AsRaw;
use niri_config::input::{HotEdgeAction, Touchpad};

// Optional extension of Wedgewood's libinput. Stock libinput remains supported.
type Configure =
    unsafe extern "C" fn(*mut c_void, c_uint, Option<extern "C" fn(c_uint, c_int, c_uint)>);

pub(super) fn configure(device: &input::Device, config: &Touchpad) {
    let mask = config
        .hot_edges
        .as_ref()
        .filter(|_| !config.off)
        .map_or(0, |edges| {
            [edges.left, edges.right, edges.top, edges.bottom]
                .into_iter()
                .enumerate()
                .filter(|(_, action)| *action == Some(HotEdgeAction::Volume))
                .fold(0, |mask, (index, _)| mask | (1 << index))
        });
    static CONFIGURE: OnceLock<Option<Configure>> = OnceLock::new();
    let Some(configure) = CONFIGURE.get_or_init(|| unsafe {
        // This exact symbol is provided by the matching libinput patch.
        let symbol = libc::dlsym(
            libc::RTLD_DEFAULT,
            c"libinput_wedgewood_config_hot_edges_v2".as_ptr(),
        );
        (!symbol.is_null()).then(|| std::mem::transmute::<*mut c_void, Configure>(symbol))
    }) else {
        if mask != 0 {
            warn!("touchpad hot edges require the Wedgewood libinput extension");
        }
        return;
    };
    unsafe {
        configure(
            device.as_raw_mut().cast(),
            mask,
            (mask != 0).then_some(hot_edge_event as _),
        )
    };
}

extern "C" fn hot_edge_event(edge: c_uint, steps: c_int, phase: c_uint) {
    // Keep libinput dispatch nonblocking and serialize the read-modify-write wpctl commands.
    type Event = (c_uint, c_int, c_uint);
    static WORKER: OnceLock<Option<mpsc::SyncSender<Event>>> = OnceLock::new();
    let sender = WORKER.get_or_init(|| {
        let (sender, receiver) = mpsc::sync_channel::<Event>(64);
        std::thread::Builder::new()
            .name("hot-edge-volume".into())
            .spawn(move || {
                while let Ok((edge, steps, phase)) = receiver.recv() {
                    if steps == 0 {
                        if let Some(edge) = ["left", "right", "top", "bottom"].get(edge as usize) {
                            // The optional shell integration must not be required for volume.
                            let _ = Command::new("qs")
                                .args([
                                    "ipc",
                                    "call",
                                    "island",
                                    "hotEdge",
                                    edge,
                                    &phase.to_string(),
                                ])
                                .stdin(Stdio::null())
                                .stdout(Stdio::null())
                                .stderr(Stdio::null())
                                .status();
                        }
                    }
                    let steps = steps.clamp(-50, 50);
                    if steps == 0 {
                        continue;
                    }
                    let sign = if steps > 0 { '+' } else { '-' };
                    let delta = format!("{}%{sign}", steps.unsigned_abs() * 2);
                    match Command::new("wpctl")
                        .args(["set-volume", "-l", "1.0", "@DEFAULT_AUDIO_SINK@", &delta])
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .status()
                    {
                        Ok(status) if status.success() => (),
                        Ok(status) => warn!(%status, "hot-edge volume command failed"),
                        Err(err) => warn!(?err, "could not run wpctl for hot-edge volume"),
                    }
                }
            })
            .ok()
            .map(|_| sender)
    });
    if let Some(sender) = sender {
        let _ = sender.try_send((edge, steps, phase));
    }
}
