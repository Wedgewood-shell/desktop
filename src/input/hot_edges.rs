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
            c"libinput_wedgewood_config_hot_edges_v3".as_ptr(),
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

const SINK: &str = "@DEFAULT_AUDIO_SINK@";
const ACTIVE: c_uint = 1;
const POSITION: c_uint = 4;

fn anchored_volume(initial: f64, travel: c_int) -> f64 {
    let initial = initial.clamp(0., 1.);
    let fraction = f64::from(travel.clamp(-10000, 10000)) / 10000.;
    if fraction < 0. {
        initial * (1. + fraction)
    } else {
        initial + (1. - initial) * fraction
    }
}

fn read_volume() -> Option<f64> {
    let output = Command::new("wpctl")
        .args(["get-volume", SINK])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = std::str::from_utf8(&output.stdout).ok()?;
    let value: f64 = text
        .strip_prefix("Volume: ")?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    value.is_finite().then_some(value)
}

extern "C" fn hot_edge_event(edge: c_uint, travel: c_int, phase: c_uint) {
    // Do not block libinput while sampling or setting volume.
    type Event = (c_uint, c_int, c_uint);
    static WORKER: OnceLock<Option<mpsc::Sender<Event>>> = OnceLock::new();
    let sender = WORKER.get_or_init(|| {
        let (sender, receiver) = mpsc::channel::<Event>();
        std::thread::Builder::new()
            .name("hot-edge-volume".into())
            .spawn(move || {
                let mut anchor = None;
                let mut last = None;
                while let Ok(first) = receiver.recv() {
                    let mut events = std::iter::once(first).chain(receiver.try_iter()).peekable();
                    while let Some((edge, mut travel, phase)) = events.next() {
                        if phase != POSITION {
                            anchor = if phase == ACTIVE {
                                read_volume().map(|volume| (edge, volume))
                            } else {
                                None
                            };
                            last = None;
                            if let Some(edge) =
                                ["left", "right", "top", "bottom"].get(edge as usize)
                            {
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
                            continue;
                        }
                        while events.peek().is_some_and(|&(next_edge, _, phase)| {
                            next_edge == edge && phase == POSITION
                        }) {
                            travel = events.next().unwrap().1;
                        }
                        let Some((active_edge, initial)) = anchor else {
                            continue;
                        };
                        if active_edge != edge {
                            continue;
                        }
                        let level = (anchored_volume(initial, travel) * 1000.).round() as u16;
                        if last == Some(level) {
                            continue;
                        }
                        let target = format!("{:.3}", f64::from(level) / 1000.);
                        match Command::new("wpctl")
                            .args(["set-volume", "-l", "1.0", SINK, &target])
                            .stdin(Stdio::null())
                            .stdout(Stdio::null())
                            .status()
                        {
                            Ok(status) if status.success() => last = Some(level),
                            Ok(status) => warn!(%status, "hot-edge volume command failed"),
                            Err(err) => warn!(?err, "could not run wpctl for hot-edge volume"),
                        }
                    }
                }
            })
            .ok()
            .map(|_| sender)
    });
    if let Some(sender) = sender {
        let _ = sender.send((edge, travel, phase));
    }
}

#[cfg(test)]
mod tests {
    use super::anchored_volume;

    #[test]
    fn both_sides_use_the_remaining_range() {
        for (start, down, up) in [(0.6, 0.3, 0.8), (0.9, 0.45, 0.95)] {
            assert_eq!(anchored_volume(start, 0), start);
            assert_eq!(anchored_volume(start, -10000), 0.);
            assert_eq!(anchored_volume(start, 10000), 1.);
            assert!((anchored_volume(start, -5000) - down).abs() < 1e-9);
            assert!((anchored_volume(start, 5000) - up).abs() < 1e-9);
        }
    }
}
