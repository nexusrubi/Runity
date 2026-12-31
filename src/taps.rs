//! Presses the places listed in SNAKE_TAPS ("seconds,x,y;…", in the app's own units), for the simulator test.
use egui::{Event, Modifiers, PointerButton, RawInput, TouchDeviceId, TouchId, TouchPhase, pos2};

/// Frames between two taps, so that a new screen is laid out before the next one.
const GAP: u32 = 3;

pub struct Taps {
    left: Vec<(f64, f32, f32)>,
    wait: u32,
    was: &'static str,
}

impl Default for Taps {
    fn default() -> Self {
        let s = std::env::var("SNAKE_TAPS").unwrap_or_default();
        let one = |t: &str| {
            let v: Vec<f64> = t.split(',').filter_map(|n| n.parse().ok()).collect();
            (v.len() == 3).then(|| (v[0], v[1] as f32, v[2] as f32))
        };
        Self { left: s.split(';').filter_map(one).collect(), wait: 0, was: "" }
    }
}

impl Taps {
    pub fn press(&mut self, raw: &mut RawInput, screen: &'static str) {
        if screen != self.was {
            eprintln!("screen {screen}");
            self.was = screen;
        }
        if self.wait > 0 {
            if self.wait == GAP {
                raw.events.push(Event::PointerGone);
            }
            self.wait -= 1;
            return;
        }
        let now = raw.time.unwrap_or_default();
        if self.left.first().is_none_or(|t| now < t.0) {
            return;
        }
        let (_, x, y) = self.left.remove(0);
        let pos = pos2(x, y);
        // Down and up in one frame: a slow simulator would turn anything longer into a long press.
        raw.events.push(Event::PointerMoved(pos));
        for down in [true, false] {
            raw.events.push(Event::Touch { device_id: TouchDeviceId(1), id: TouchId(1), phase: if down { TouchPhase::Start } else { TouchPhase::End }, pos, force: None });
            raw.events.push(Event::PointerButton { pos, button: PointerButton::Primary, pressed: down, modifiers: Modifiers::NONE });
        }
        self.wait = GAP;
        eprintln!("tap {x} {y} on {screen} at {now:.1}");
    }
}
