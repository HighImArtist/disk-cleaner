//! Runs a list of steps from DISK_CLEANER_DEMO and saves pictures, to check the window without a hand on the mouse.
//! Prints when the first picture with something in it was there. Steps, one per line: `move x y`,
//! `click x y`, `key Space`, `say`, `wait 0.5`, `idle`, `shot name`, `open x`, `pick x`,
//! `do trash|undo|ask|empty|up|...`, `quit`.
use crate::app::App;
use eframe::egui::{self, Context};
use std::collections::VecDeque;

pub struct Demo {
    steps: VecDeque<String>,
    until: f64,
    out: String,
    pub events: Vec<egui::Event>,
    frames: (u32, f64, f32),
    busy: f32,
    first: Option<f64>,
}

impl Demo {
    pub fn from_env() -> Option<Self> {
        let file = std::env::var("DISK_CLEANER_DEMO").ok()?;
        let steps = std::fs::read_to_string(&file).ok()?.lines().map(str::to_owned).collect();
        Some(Demo { steps, until: 0.0, out: file + "-", events: vec![], frames: (0, 0.0, 0.0), busy: 0.0, first: None })
    }

    pub fn step(&mut self, app: &mut App, ctx: &Context, busy: f32) {
        ctx.request_repaint();
        let (now, dt) = ctx.input(|i| (i.time, i.unstable_dt));
        if self.first.is_none() && app.filled() {
            self.first = Some(now);
            println!("first list after {:.2} s", now);
        }
        self.frames.0 += 1;
        self.busy += busy;
        self.frames.2 = self.frames.2.max(dt);
        while now >= self.until {
            let Some(s) = self.steps.pop_front() else { return };
            let (cmd, arg) = s.split_once(' ').unwrap_or((&s, ""));
            match cmd {
                "wait" => self.until = now + arg.parse::<f64>().unwrap_or(0.0),
                "idle" if !app.idle() => {
                    self.steps.push_front(s);
                    return;
                }
                "move" | "click" => {
                    let pos = point(arg);
                    self.events.push(egui::Event::PointerMoved(pos));
                    if cmd == "click" {
                        self.steps.push_front(format!("up {arg}"));
                        self.steps.push_front(format!("down {arg}"));
                    }
                    self.until = now + 0.06;
                }
                "down" | "up" => {
                    let pos = point(arg);
                    self.events.push(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: cmd == "down",
                        modifiers: Default::default(),
                    });
                    self.until = now + 0.06;
                }
                "key" => {
                    if let Some(key) = egui::Key::from_name(arg) {
                        for pressed in [true, false] {
                            self.events.push(egui::Event::Key {
                                key,
                                physical_key: None,
                                pressed,
                                repeat: false,
                                modifiers: Default::default(),
                            });
                        }
                    }
                    self.until = now + 0.06;
                }
                "type" => self.events.push(egui::Event::Text(arg.into())),
                "say" => println!("{}", app.state()),
                "open" => app.demo_open(ctx, arg),
                "pick" => app.demo_pick(arg),
                "do" => app.demo_do(ctx, arg),
                "count" => {
                    println!(
                        "{arg}: {:.0} frames a second, slowest {:.1} ms, {:.2} ms of work each",
                        self.frames.0 as f64 / (now - self.frames.1),
                        self.frames.2 * 1e3,
                        self.busy * 1e3 / self.frames.0 as f32
                    );
                    self.busy = 0.0;
                    self.frames = (0, now, 0.0);
                }
                "shot" => {
                    let file = format!("{}{arg}.ppm", self.out);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                        let mut b = format!("P6 {} {} 255\n", img.resolution()[0], img.resolution()[1]).into_bytes();
                        b.extend(img.pixels().iter().flat_map(|p| [p.r(), p.g(), p.b()]));
                        let _ = std::fs::write(file, b);
                    })));
                    self.until = now + 0.06;
                }
                "quit" => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                _ => {}
            }
        }
    }
}

/// "x y" as a place in the window.
fn point(arg: &str) -> egui::Pos2 {
    let mut n = arg.split(' ').filter_map(|x| x.parse::<f32>().ok());
    egui::pos2(n.next().unwrap_or(0.0), n.next().unwrap_or(0.0))
}
