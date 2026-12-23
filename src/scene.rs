//! Lo sfondo vivo: una rete di punti che si muove piano, si scosta dal cursore e gli si aggancia.

use std::array;
use std::time::Instant;

use windows_sys::Win32::Graphics::Gdi::GdiFlush;

use crate::draw;
use crate::paint::{ACCENT_HOT, Surface};
use crate::window::SIZE;

// Misure a 96 DPI, velocità in pixel al secondo.
const POINTS: usize = 80;
const LINK: f32 = 96.0;
const TOUCH: f32 = 130.0;
const DRIFT: f32 = 16.0;
const PUSH: f32 = 170.0;

struct Point {
    position: [f32; 2],
    speed: [f32; 2],
}

pub struct Scene {
    /// Ciò che non si muove: pannelli e icona.
    still: Surface,
    /// Lo sfondo com'è adesso: ogni controllo trasparente ne copia il suo pezzo.
    pub frame: Surface,
    scale: f32,
    points: [Point; POINTS],
    cursor: Option<[f32; 2]>,
    last: Instant,
}

fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

impl Scene {
    pub fn new(scale: f32) -> Scene {
        let mut seed = 11u32;
        let mut random = |from: f32, to: f32| {
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
            from + (seed >> 16 & 0x7FFF) as f32 / 32768.0 * (to - from)
        };
        let points = array::from_fn(|_| Point {
            position: SIZE.map(|side| random(0.0, side as f32)),
            speed: [random(-DRIFT, DRIFT), random(-DRIFT, DRIFT)],
        });
        let still = draw::still(scale);
        let frame = Surface::new(still.width, still.height);
        Scene { still, frame, scale, points, cursor: None, last: Instant::now() }
    }

    /// Muove i punti del tempo passato; `cursor` è in pixel della finestra.
    pub fn advance(&mut self, cursor: Option<[i32; 2]>) {
        let elapsed = self.last.elapsed().as_secs_f32().min(0.05); // dopo una pausa riprende senza saltare
        self.last = Instant::now();
        self.cursor = cursor.map(|point| point.map(|v| v as f32 / self.scale));
        for Point { position, speed } in &mut self.points {
            for axis in 0..2 {
                position[axis] += speed[axis] * elapsed;
            }
            if let Some(cursor) = self.cursor {
                let away = distance(*position, cursor).max(1.0);
                if away < TOUCH {
                    let push = PUSH * (1.0 - away / TOUCH) * elapsed / away;
                    for axis in 0..2 {
                        position[axis] += (position[axis] - cursor[axis]) * push;
                    }
                }
            }
            for axis in 0..2 {
                let limit = SIZE[axis] as f32;
                if !(0.0..=limit).contains(&position[axis]) {
                    position[axis] = position[axis].clamp(0.0, limit);
                    speed[axis] = -speed[axis];
                }
            }
        }
    }

    pub fn compose(&self) {
        self.still.copy_to(self.frame.hdc, &self.frame.area(), [0, 0]);
        unsafe { GdiFlush() }; // GDI deve aver finito prima di toccare i pixel
        let line = |a: [f32; 2], b: [f32; 2], reach: f32, strength: f32| {
            let away = distance(a, b);
            if away < reach {
                let ends = [a, b].map(|point| point.map(|v| v * self.scale));
                self.frame.thin_line(ends[0], ends[1], ACCENT_HOT, strength * (1.0 - away / reach));
            }
        };
        for (i, point) in self.points.iter().enumerate() {
            for other in &self.points[i + 1..] {
                line(point.position, other.position, LINK, 0.25);
            }
            if let Some(cursor) = self.cursor {
                line(point.position, cursor, TOUCH, 0.75);
            }
            self.frame.dot(point.position.map(|v| v * self.scale), 1.5 * self.scale, ACCENT_HOT, 0.35);
        }
    }
}
