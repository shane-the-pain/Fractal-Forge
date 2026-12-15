// SPDX-License-Identifier: GPL-3.0-or-later

//! L-systems, as in Fractint's `.l` files (SPEC.md, "`.l` L-system files"):
//! an axiom and rewriting rules, expanded `order` times and drawn by a
//! turtle into line segments.
//!
//! The turtle follows Fractint's commands, worked out from its
//! documentation and behaviour (this is not its code):
//!
//! | Command | Effect |
//! | --- | --- |
//! | `F`, `G` | Draw, move one step in the direction of the angle counter |
//! | `D`, `M` | Draw, move one step in the direction of the separate angle in degrees |
//! | `+`, `-` | Turn the angle counter one step (360/`angle` degrees) left, right |
//! | `\|` | Turn the angle counter half way round |
//! | `\n`, `/n` | Turn the angle in degrees left, right by `n` |
//! | `!` | Swap the meaning of `+` and `-`, `\` and `/` |
//! | `@n` | Multiply the step by `n` (`@Qn` square root, `@In` inverse, both may combine) |
//! | `[`, `]` | Save, restore position, angles, step, direction and color |
//! | `Cn`, `<n`, `>n` | Set, add to, subtract from the palette color |
//!
//! Symbols with a rule are rewritten while expansions remain and drawn as
//! commands at the last level; anything else is ignored when drawing.
//! Positions are worked out in `f64` with the y axis up; the drawing is
//! scaled to the view afterwards, so the step size does not matter.

use bytemuck::{Pod, Zeroable};

/// The color the turtle starts with (Fractint's default, white in its
/// default palette).
pub const START_COLOR: u32 = 15;

/// Most turtle commands carried out for one drawing, so a huge order with
/// few visible lines still finishes.
pub const MAX_STEPS: u64 = 200_000_000;

/// One turtle command: its symbol (lower case) and number, if it takes one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Command {
    /// The symbol, lower case.
    pub symbol: u8,
    /// The number after `/`, `\`, `@`, `C`, `<` or `>`; 0 otherwise.
    pub number: f64,
}

/// An L-system: the axiom and the rules, ready to draw.
#[derive(Clone, Debug, PartialEq)]
pub struct LSystem {
    /// The entry name.
    pub name: String,
    /// Turns per circle for `+` and `-` (`angle n` turns by 360/n degrees).
    pub angle: u32,
    /// The commands to start from.
    pub axiom: Vec<Command>,
    /// Each symbol with a rule and what it becomes, in file order.
    pub rules: Vec<(u8, Vec<Command>)>,
}

/// A line the turtle drew, in drawing units with y up. Laid out for the GPU.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Segment {
    /// Start point.
    pub from: [f32; 2],
    /// End point.
    pub to: [f32; 2],
    /// Palette color.
    pub color: u32,
    /// Generations since the wood this line belongs to sprouted: 0 for a
    /// line new in the last rewrite (see [`LSystem::draw`]). The GPU
    /// ignores it; Step mode colors lines by it.
    pub age: u32,
}

/// What a drawing came to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawing {
    /// The lines, in drawing order.
    pub segments: Vec<Segment>,
    /// Every position the turtle reached, drawn or not: x min, x max,
    /// y min, y max.
    pub bounds: [f64; 4],
    /// Whether the drawing stopped early at the segment or step limit.
    pub truncated: bool,
}

/// Reads the number after a command at `bytes[*i]` (Fractint's rules:
/// optional `q` and `i` prefixes, then digits and points; anything not
/// positive is 0), leaving `*i` on its last character.
fn number(bytes: &[u8], i: &mut usize) -> f64 {
    let (mut root, mut inverse) = (false, false);
    for _ in 0..2 {
        match bytes.get(*i + 1) {
            Some(b'q') => {
                root = true;
                *i += 1;
            }
            Some(b'i') => {
                inverse = true;
                *i += 1;
            }
            _ => {}
        }
    }
    let start = *i + 1;
    let mut end = start;
    while end < bytes.len() && (bytes[end].is_ascii_digit() || bytes[end] == b'.') {
        end += 1;
    }
    *i = end - 1;
    let text = std::str::from_utf8(&bytes[start..end]).unwrap_or("");
    let mut v = leading_float(text);
    if !v.is_finite() || v <= 0.0 {
        return 0.0;
    }
    if root {
        v = v.sqrt();
    }
    if inverse {
        v = 1.0 / v;
    }
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

/// A character as an L-system symbol: lower case, and one byte (characters
/// past Latin-1 become `?`), so text and symbols convert both ways.
pub fn symbol_of(c: char) -> u8 {
    let c = c.to_ascii_lowercase();
    u8::try_from(u32::from(c)).unwrap_or(b'?')
}

/// The number at the start of `text`, as C's `atof` reads it ("1.5.2" is
/// 1.5, "" and "." are 0).
fn leading_float(text: &str) -> f64 {
    let mut end = 0;
    let mut dot = false;
    for (k, c) in text.char_indices() {
        if c == '.' {
            if dot {
                break;
            }
            dot = true;
        } else if !c.is_ascii_digit() {
            break;
        }
        end = k + c.len_utf8();
    }
    text[..end].parse().unwrap_or(0.0)
}

/// Turns command text into commands (lower case; numbers belong to the
/// command before them).
pub fn commands(text: &str) -> Vec<Command> {
    let symbols: Vec<u8> = text.chars().map(symbol_of).collect();
    let bytes = symbols.as_slice();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let symbol = bytes[i];
        let number = match symbol {
            b'/' | b'\\' | b'@' | b'c' | b'<' | b'>' => number(bytes, &mut i),
            _ => 0.0,
        };
        out.push(Command { symbol, number });
        i += 1;
    }
    out
}

/// Symbols that are commands and may not have rules.
pub const RESERVED: &[u8] = b"+-/\\@|!c<>[]";

/// Commands as `.l` text: each symbol, with its number when it takes one.
fn command_text(commands: &[Command]) -> String {
    let mut out = String::new();
    for c in commands {
        out.push(char::from(c.symbol));
        if matches!(c.symbol, b'/' | b'\\' | b'@' | b'c' | b'<' | b'>') {
            out.push_str(&format!("{}", c.number));
        }
    }
    out
}

impl LSystem {
    /// The system as a `.l` entry that reads back as the same system (in
    /// lower case, with `@q`/`@i` numbers worked out).
    pub fn to_text(&self) -> String {
        let mut out = format!(
            "{} {{\n  angle {}\n  axiom {}\n",
            self.name,
            self.angle,
            command_text(&self.axiom)
        );
        for (symbol, commands) in &self.rules {
            out.push_str(&format!(
                "  {}={}\n",
                char::from(*symbol),
                command_text(commands)
            ));
        }
        out.push('}');
        out
    }

    /// Builds an L-system from its parts as text. A symbol defined twice has
    /// the second text added to the first, as in Fractint.
    pub fn new(name: &str, angle: u32, axiom: &str, rules: &[(char, String)]) -> Self {
        let mut merged: Vec<(u8, String)> = Vec::new();
        for (symbol, text) in rules {
            let s = symbol_of(*symbol);
            match merged.iter_mut().find(|(m, _)| *m == s) {
                Some((_, t)) => t.push_str(text),
                None => merged.push((s, text.clone())),
            }
        }
        Self {
            name: name.to_string(),
            angle: angle.max(1),
            axiom: commands(axiom),
            rules: merged.into_iter().map(|(s, t)| (s, commands(&t))).collect(),
        }
    }

    /// Draws the system expanded `order` times, stopping after
    /// `max_segments` lines.
    ///
    /// Each line gets an age: how many rewrites ago its wood sprouted. A
    /// symbol written by a rule is new wood, unless the symbol it came from
    /// was a line whose rule only makes more line (like `F=FF`, a stem
    /// growing longer): then it is the same wood, one rewrite older. So
    /// lines grown from a bud (`X`) are new and stems age, while a rule that
    /// reshapes every line (`F=F+F--F+F`) makes everything new each time.
    pub fn draw(&self, order: u32, max_segments: usize) -> Drawing {
        let mut table: [Option<usize>; 256] = [None; 256];
        for (k, (s, _)) in self.rules.iter().enumerate() {
            table[usize::from(*s)].get_or_insert(k);
        }
        let stretches: Vec<bool> = self.rules.iter().map(|(_, b)| stretches(b)).collect();
        let mut turtle = Turtle::new(self.angle);
        let mut out = Drawing::default();
        // Depth-first expansion without building the expanded string:
        // each frame walks one rule's commands, with the generation its
        // commands' wood sprouted in.
        let mut frames: Vec<(&[Command], usize, u32, u32)> = vec![(&self.axiom, 0, order, 0)];
        let mut steps: u64 = 0;
        while let Some(frame) = frames.last_mut() {
            let (cmds, idx, depth, born) = *frame;
            if idx >= cmds.len() {
                frames.pop();
                continue;
            }
            frame.1 += 1;
            steps += 1;
            if steps > MAX_STEPS {
                out.truncated = true;
                break;
            }
            let cmd = cmds[idx];
            if depth > 0 {
                if let Some(k) = table[usize::from(cmd.symbol)] {
                    // The body is the string one rewrite on.
                    let level = order - depth + 1;
                    let child = if is_move(cmd.symbol) && stretches[k] {
                        born
                    } else {
                        level
                    };
                    frames.push((&self.rules[k].1, 0, depth - 1, child));
                    continue;
                }
            }
            if let Some(mut seg) = turtle.run(cmd) {
                if out.segments.len() >= max_segments {
                    out.truncated = true;
                    break;
                }
                seg.age = order.saturating_sub(born);
                out.segments.push(seg);
            }
        }
        out.bounds = turtle.bounds;
        out
    }

    /// Lines drawn and turtle commands carried out at each order from 0 to
    /// `max_order`, without drawing (both saturate at `u64::MAX`).
    pub fn sizes(&self, max_order: u32) -> Vec<Size> {
        let mut table: [Option<usize>; 256] = [None; 256];
        for (k, (s, _)) in self.rules.iter().enumerate() {
            table[usize::from(*s)].get_or_insert(k);
        }
        // Per symbol, at the current depth: lines and steps of expanding it.
        let leaf = |c: &Command| Size {
            lines: u64::from(matches!(c.symbol, b'f' | b'd')),
            steps: 1,
        };
        let mut per: Vec<Size> = (0..256u32)
            .map(|s| {
                leaf(&Command {
                    symbol: s as u8,
                    number: 0.0,
                })
            })
            .collect();
        let total = |cmds: &[Command], per: &[Size]| {
            cmds.iter().fold(Size::default(), |acc, c| {
                let s = per[usize::from(c.symbol)];
                Size {
                    lines: acc.lines.saturating_add(s.lines),
                    steps: acc.steps.saturating_add(s.steps),
                }
            })
        };
        let mut out = vec![total(&self.axiom, &per)];
        for _ in 0..max_order {
            // One more level: a symbol with a rule is one step plus its body
            // at the level below.
            let next: Vec<Size> = (0..256usize)
                .map(|s| match table[s] {
                    Some(k) => {
                        let b = total(&self.rules[k].1, &per);
                        Size {
                            lines: b.lines,
                            steps: b.steps.saturating_add(1),
                        }
                    }
                    None => per[s],
                })
                .collect();
            per = next;
            out.push(total(&self.axiom, &per));
        }
        out
    }

    /// The highest order worth stepping to: the last before the drawing
    /// would pass `max_segments` lines or [`MAX_STEPS`] commands, or stops
    /// changing (no symbol left to rewrite); at most 30.
    pub fn last_order(&self, max_segments: usize) -> u32 {
        let sizes = self.sizes(30);
        let mut last = 0;
        for (o, s) in sizes.iter().enumerate().skip(1) {
            let fits = s.lines <= max_segments as u64 && s.steps <= MAX_STEPS;
            if !fits || *s == sizes[o - 1] {
                break;
            }
            last = o as u32;
        }
        last
    }
}

/// How big a drawing is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Size {
    /// Lines drawn.
    pub lines: u64,
    /// Turtle commands carried out, rewritten symbols included.
    pub steps: u64,
}

/// Whether a symbol moves the turtle along a line (`F`, `G`, `D`, `M`).
fn is_move(symbol: u8) -> bool {
    matches!(symbol, b'f' | b'g' | b'd' | b'm')
}

/// Whether a rule only makes more line: moves, steps and colors, no turns
/// or branches (`F=FF`, `F=C2F@2F`).
fn stretches(body: &[Command]) -> bool {
    !body.is_empty()
        && body
            .iter()
            .all(|c| is_move(c.symbol) || matches!(c.symbol, b'@' | b'c' | b'<' | b'>'))
}

/// The turtle's state.
#[derive(Clone, Copy, Debug)]
struct State {
    x: f64,
    y: f64,
    /// Steps of 360/n degrees, 0 to n - 1.
    turns: u32,
    /// Radians, for `D` and `M`.
    radians: f64,
    step: f64,
    reverse: bool,
    color: u32,
}

struct Turtle {
    n: u32,
    /// Unit vectors for each step of the angle counter.
    dirs: Vec<(f64, f64)>,
    state: State,
    stack: Vec<State>,
    /// `[` past [`MAX_NESTING`], waiting for their `]`.
    overflow: u64,
    bounds: [f64; 4],
}

/// Deepest `[` nesting kept. Deeper `[`/`]` pairs are counted and skipped
/// (Fractint gives up on running out of stack; bad input must not exhaust
/// memory here).
pub const MAX_NESTING: usize = 4096;

/// Largest angle count with a table of directions.
const DIR_TABLE_MAX: u32 = 4096;

/// The unit step for `i` turns of 360/`n` degrees. Counter steps turn
/// clockwise on Fractint's y-down screen, so with y up they turn the other
/// way.
fn direction(i: u32, n: u32) -> (f64, f64) {
    let a = std::f64::consts::TAU * f64::from(i) / f64::from(n);
    (a.cos(), -a.sin())
}

impl Turtle {
    fn new(n: u32) -> Self {
        let n = n.max(1);
        // A table for the usual few angles; huge counts work them out as
        // they come.
        let dirs = if n <= DIR_TABLE_MAX {
            (0..n).map(|i| direction(i, n)).collect()
        } else {
            Vec::new()
        };
        Self {
            n,
            dirs,
            state: State {
                x: 0.0,
                y: 0.0,
                turns: 0,
                radians: 0.0,
                step: 1.0,
                reverse: false,
                color: START_COLOR,
            },
            stack: Vec::new(),
            overflow: 0,
            bounds: [0.0; 4],
        }
    }

    fn turn(&mut self, left: bool) {
        let s = &mut self.state;
        // `+` turns left (counter-clockwise on screen) unless reversed.
        // `turns` stays below `n`, so neither step can overflow.
        if left != s.reverse {
            s.turns = if s.turns == 0 {
                self.n - 1
            } else {
                s.turns - 1
            };
        } else {
            s.turns = if s.turns + 1 >= self.n {
                0
            } else {
                s.turns + 1
            };
        }
    }

    /// Moves one step along `dir`; returns the segment if `draw`.
    fn advance(&mut self, dir: (f64, f64), draw: bool) -> Option<Segment> {
        let s = &mut self.state;
        let from = [s.x as f32, s.y as f32];
        s.x += s.step * dir.0;
        s.y += s.step * dir.1;
        let b = &mut self.bounds;
        b[0] = b[0].min(s.x);
        b[1] = b[1].max(s.x);
        b[2] = b[2].min(s.y);
        b[3] = b[3].max(s.y);
        draw.then_some(Segment {
            from,
            to: [s.x as f32, s.y as f32],
            color: s.color,
            age: 0,
        })
    }

    fn run(&mut self, cmd: Command) -> Option<Segment> {
        let n = cmd.number;
        match cmd.symbol {
            b'+' => self.turn(true),
            b'-' => self.turn(false),
            b'|' => {
                let half = u64::from(self.state.turns) + u64::from(self.n / 2);
                self.state.turns = (half % u64::from(self.n)) as u32;
            }
            b'!' => self.state.reverse = !self.state.reverse,
            // `\` turns left, `/` right (y up), swapped by `!`.
            b'\\' | b'/' => {
                let left = (cmd.symbol == b'\\') != self.state.reverse;
                let r = n.to_radians();
                self.state.radians += if left { r } else { -r };
            }
            b'@' => self.state.step *= n,
            b'f' | b'g' => {
                let dir = self
                    .dirs
                    .get(self.state.turns as usize)
                    .copied()
                    .unwrap_or_else(|| direction(self.state.turns, self.n));
                return self.advance(dir, cmd.symbol == b'f');
            }
            b'd' | b'm' => {
                let a = self.state.radians;
                return self.advance((a.cos(), a.sin()), cmd.symbol == b'd');
            }
            b'c' => self.state.color = (n as u32) % 256,
            b'<' => {
                let c = (self.state.color + (n as u32 % 256)) % 256;
                self.state.color = if c == 0 { 1 } else { c };
            }
            b'>' => {
                let c = (self.state.color + 256 - (n as u32 % 256)) % 256;
                self.state.color = if c == 0 { 255 } else { c };
            }
            b'[' => {
                if self.stack.len() < MAX_NESTING {
                    self.stack.push(self.state);
                } else {
                    self.overflow += 1;
                }
            }
            b']' => {
                if self.overflow > 0 {
                    self.overflow -= 1;
                } else if let Some(s) = self.stack.pop() {
                    self.state = s;
                }
            }
            _ => {}
        }
        None
    }
}

/// The view that shows a drawing with `bounds` whole, as Fractint frames
/// it (a few pixels of margin): centre and the height it spans, for an
/// image `aspect` (width / height) wide.
pub fn fit(bounds: [f64; 4], aspect: f64) -> ([f64; 2], f64) {
    let [x0, x1, y0, y1] = bounds;
    let w = (x1 - x0).max(1e-9);
    let h = (y1 - y0).max(1e-9);
    let height = (h * 1.02).max(w * 1.02 / aspect.max(1e-6));
    ([(x0 + x1) * 0.5, (y0 + y1) * 0.5], height)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawn::MAX_SEGMENTS;

    fn koch() -> LSystem {
        LSystem::new("Koch", 6, "F--F--F", &[('F', "F+F--F+F".to_string())])
    }

    #[test]
    fn orders_multiply_the_segments() {
        let k = koch();
        assert_eq!(k.draw(0, usize::MAX).segments.len(), 3);
        assert_eq!(k.draw(1, usize::MAX).segments.len(), 12);
        assert_eq!(k.draw(3, usize::MAX).segments.len(), 3 * 64);
        let capped = k.draw(3, 100);
        assert!(capped.truncated);
        assert_eq!(capped.segments.len(), 100);
    }

    #[test]
    fn the_turtle_turns_like_fractints() {
        // A square drawn with left turns goes counter-clockwise (y up).
        let sq = LSystem::new("Sq", 4, "F+F+F+F", &[]);
        let d = sq.draw(0, usize::MAX);
        let ends: Vec<[f32; 2]> = d.segments.iter().map(|s| s.to).collect();
        let close =
            |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6;
        assert!(close(ends[0], [1.0, 0.0]));
        assert!(close(ends[1], [1.0, 1.0]));
        assert!(close(ends[2], [0.0, 1.0]));
        assert!(close(ends[3], [0.0, 0.0]));
        let want = [0.0, 1.0, 0.0, 1.0];
        assert!(d.bounds.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-9));
        // `!` swaps the turns (so `+` and `\` turn right), `|` turns
        // round, and D and M use the angle in degrees.
        let t = LSystem::new("T", 4, "!+F|F\\90D/90M", &[]);
        let d = t.draw(0, usize::MAX);
        assert!(close(d.segments[0].to, [0.0, -1.0]));
        assert!(close(d.segments[1].to, [0.0, 0.0]));
        assert!(close(d.segments[2].to, [0.0, -1.0]));
        assert_eq!(d.segments.len(), 3);
        assert!((d.bounds[1] - 1.0).abs() < 1e-9, "M moves without drawing");
    }

    #[test]
    fn numbers_steps_brackets_and_colors() {
        let c = commands("@IQ4F\\22.5c7<3>20");
        assert_eq!(c[0].symbol, b'@');
        assert!((c[0].number - 0.5).abs() < 1e-12);
        assert_eq!(c[1].symbol, b'f');
        assert!((c[2].number - 22.5).abs() < 1e-12);
        assert_eq!(c.len(), 6);
        let s = LSystem::new("S", 4, "C2F[@.5<3F]F>3F", &[]);
        let d = s.draw(0, usize::MAX);
        let colors: Vec<u32> = d.segments.iter().map(|g| g.color).collect();
        assert_eq!(colors, [2, 5, 2, 255]);
        // The bracket put the turtle back where it was, step and all.
        assert_eq!(d.segments[1].to, [1.5, 0.0]);
        assert_eq!(d.segments[2].to, [2.0, 0.0]);
        assert_eq!(d.segments[3].to, [3.0, 0.0]);
    }

    #[test]
    fn rules_rewrite_until_the_last_level() {
        // `X` has a rule and no drawing meaning; `F=` deletes F.
        let dragon = LSystem::new(
            "Dragon",
            8,
            "FX",
            &[
                ('F', String::new()),
                ('y', "+FX--FY+".to_string()),
                ('x', "-FX++FY-".to_string()),
            ],
        );
        assert_eq!(dragon.draw(1, usize::MAX).segments.len(), 2);
        assert_eq!(dragon.draw(10, usize::MAX).segments.len(), 1 << 10);
        // Rules given twice are joined.
        let twice = LSystem::new("T", 4, "A", &[('a', "F".into()), ('A', "+F".into())]);
        assert_eq!(twice.rules.len(), 1);
        assert_eq!(twice.draw(1, usize::MAX).segments.len(), 2);
    }

    #[test]
    fn fitting_keeps_the_whole_drawing() {
        let (c, h) = fit([0.0, 4.0, -1.0, 1.0], 1.0);
        assert_eq!(c, [2.0, 0.0]);
        assert!(h >= 4.0);
        let (_, h) = fit([0.0, 4.0, -1.0, 1.0], 4.0);
        assert!((2.0..2.1).contains(&h));
    }

    /// An original plant (the Field guide's Sapling): a bud grows a stem
    /// with three side buds and a new one; stems double in length.
    fn sapling() -> LSystem {
        LSystem::new(
            "Sapling",
            18,
            "++++C190X",
            &[
                ('X', "F[+>16X]F[-->16X][+++>16X]F>16X".to_string()),
                ('F', "FF".to_string()),
            ],
        )
    }

    fn ages(d: &Drawing) -> Vec<u32> {
        d.segments.iter().map(|s| s.age).collect()
    }

    #[test]
    fn new_wood_is_age_zero_and_stems_age() {
        let s = sapling();
        // Generation 1: the first bud's three stems, all new.
        assert_eq!(ages(&s.draw(1, MAX_SEGMENTS)), vec![0; 3]);
        // Generation 2: those stems doubled (6 lines, a generation old)
        // and four new buds' stems (12 lines).
        let d = s.draw(2, MAX_SEGMENTS);
        let mut a = ages(&d);
        a.sort_unstable();
        assert_eq!(a, [vec![0; 12], vec![1; 6]].concat());
        // The first stem is the oldest wood; a bud's stem is the newest.
        assert_eq!(d.segments[0].age, 1);
        let g3 = s.draw(3, MAX_SEGMENTS);
        assert_eq!(g3.segments[0].age, 2);
        assert_eq!(g3.segments.iter().map(|s| s.age).max(), Some(2));
        // A rule that reshapes every line makes everything new.
        for order in 0..4 {
            assert!(koch()
                .draw(order, MAX_SEGMENTS)
                .segments
                .iter()
                .all(|s| s.age == 0));
        }
        // Lines with no rule at all keep aging from the axiom.
        let still = LSystem::new("Still", 4, "FX", &[('X', "+F".to_string())]);
        assert_eq!(ages(&still.draw(2, MAX_SEGMENTS)), vec![2, 1]);
    }

    #[test]
    fn sizes_count_without_drawing() {
        let dragon = LSystem::new(
            "Dragon",
            4,
            "FX",
            &[('X', "X+YF+".to_string()), ('Y', "-FX-Y".to_string())],
        );
        for system in [koch(), sapling(), dragon] {
            let sizes = system.sizes(7);
            assert_eq!(sizes.len(), 8);
            for (order, size) in sizes.iter().enumerate() {
                let d = system.draw(order as u32, MAX_SEGMENTS);
                assert_eq!(
                    size.lines,
                    d.segments.len() as u64,
                    "{} {order}",
                    system.name
                );
            }
        }
        assert_eq!(koch().sizes(2)[2].lines, 3 * 16);
    }

    #[test]
    fn the_last_order_fits_the_line_limit() {
        // 3 × 4ⁿ lines: 786,432 at order 9, over a million at 10.
        assert_eq!(koch().last_order(MAX_SEGMENTS), 9);
        assert!(!koch().draw(9, MAX_SEGMENTS).truncated);
        assert_eq!(koch().last_order(1000), 4);
        // Nothing to rewrite: every order looks the same.
        assert_eq!(
            LSystem::new("Sq", 4, "F+F+F+F", &[]).last_order(MAX_SEGMENTS),
            0
        );
        // A rule that only turns stops changing the line count, but still
        // changes the drawing.
        let turn = LSystem::new("Turn", 8, "X", &[('X', "+FX".to_string())]);
        assert_eq!(turn.last_order(MAX_SEGMENTS), 30);
    }
}
