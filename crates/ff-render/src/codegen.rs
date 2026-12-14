// SPDX-License-Identifier: GPL-3.0-or-later

//! IR to WGSL: one compute shader per formula.
//!
//! The generated shader is the prelude (`shaders/formula_params.wgsl` and
//! `shaders/common.wgsl`), a bailout-test function and an entry point that
//! runs the program for one pixel exactly as `ff_formula::Interpreter` does:
//! predefined variables get
//! their values, the initialization block runs once, the iteration block runs
//! until its last value has a zero real part or `max_iter - 1` runs, and the
//! result goes into a [`ff_core::PixelRecord`].
//!
//! Values (`%n` in the IR) become `let` bindings, or function-level `var`s when
//! a value is used outside the block that defines it; variables become `var`s.

use std::collections::HashSet;
use std::fmt::{self, Write as _};

use ff_core::ir::{BailoutTest, BinOp, Block, Func, Op, Predef, Program, Stmt, Val, VarKind};
use ff_core::{InsideTrack, OutsideTrack};

/// The shared part of every formula shader.
pub const PRELUDE: &str = concat!(
    include_str!("shaders/formula_params.wgsl"),
    include_str!("shaders/common.wgsl")
);

/// The part of the prelude every iterate pass shares (records, math, record
/// helpers); the perturbation pass uses it too.
pub const COMMON: &str = include_str!("shaders/common.wgsl");

/// Choices baked into a shader rather than passed as parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShaderOptions {
    /// What `bailtest()` tests.
    pub bailout_test: BailoutTest,
    /// Run the extra iterations for smooth colouring after an escape.
    pub smooth: bool,
    /// What to record about orbits that stay inside.
    pub inside_track: InsideTrack,
    /// What to record about orbits that escape.
    pub outside_track: OutsideTrack,
}

impl ShaderOptions {
    /// Plain options: final `z` recorded, no orbit tracking.
    pub fn new(bailout_test: BailoutTest, smooth: bool) -> Self {
        Self {
            bailout_test,
            smooth,
            inside_track: InsideTrack::FinalZ,
            outside_track: OutsideTrack::FinalZ,
        }
    }
}

/// Why a program could not be turned into WGSL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodegenError(pub String);

impl fmt::Display for CodegenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CodegenError {}

/// WGSL for `program`, which must already have its functions bound
/// ([`Program::bind_fns`]).
pub fn generate(program: &Program, options: ShaderOptions) -> Result<String, CodegenError> {
    if program.fn_slots != 0 {
        return Err(CodegenError(format!(
            "`{}` still has unbound fn slots; call bind_fns first",
            program.name
        )));
    }
    let mut hoisted = HashSet::new();
    let mut scopes = vec![HashSet::new()];
    find_hoisted(&program.init, &mut scopes, &mut hoisted, false)?;
    find_hoisted(&program.body, &mut scopes, &mut hoisted, true)?;

    let mut g = Gen {
        program,
        out: String::with_capacity(PRELUDE.len() + 4096),
        hoisted,
        indent: 1,
    };
    g.out.push_str(PRELUDE);
    g.out.push_str("\n// ---- generated for `");
    g.out.push_str(&sanitize_comment(&program.name));
    g.out.push_str("` ----\n\n");
    g.bail_fn(options.bailout_test);
    g.main(options);
    Ok(g.out)
}

/// Parses and validates WGSL with naga, as wgpu does before compiling it, but
/// returns the problem instead of raising a device error.
pub fn validate(wgsl: &str) -> Result<(), CodegenError> {
    use wgpu::naga;
    let module =
        naga::front::wgsl::parse_str(wgsl).map_err(|e| CodegenError(e.emit_to_string(wgsl)))?;
    // pack2x16float needs the f16-in-f32 capability, which every backend Fractal
    // Forge targets has.
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::SHADER_FLOAT16_IN_FLOAT32,
    )
    .validate(&module)
    .map_err(|e| CodegenError(e.emit_to_string(wgsl)))?;
    Ok(())
}

fn sanitize_comment(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}

/// A WGSL `f32` expression for `v`, exactly the `f32` the CPU interpreter uses.
pub fn f32_literal(v: f64) -> String {
    let f = v as f32;
    if f.is_nan() {
        "bitcast<f32>(0x7fc00000u)".into()
    } else if f == f32::INFINITY {
        "f_inf()".into()
    } else if f == f32::NEG_INFINITY {
        "(-f_inf())".into()
    } else {
        format!("{f:?}f")
    }
}

fn operands(op: &Op) -> Vec<Val> {
    match op {
        Op::Const(_) | Op::Load(_) => vec![],
        Op::Neg(a)
        | Op::Mod(a)
        | Op::Call(_, a)
        | Op::FnSlot(_, a)
        | Op::Srand(a)
        | Op::BailTest(a) => {
            vec![*a]
        }
        Op::Bin(_, a, b) => vec![*a, *b],
    }
}

/// Marks values used outside the block that defines them. `scopes` holds the
/// values visible at this point, innermost last.
fn find_hoisted(
    block: &Block,
    scopes: &mut Vec<HashSet<u32>>,
    hoisted: &mut HashSet<u32>,
    new_scope: bool,
) -> Result<(), CodegenError> {
    if new_scope {
        scopes.push(HashSet::new());
    }
    let check = |v: &Val, scopes: &Vec<HashSet<u32>>, hoisted: &mut HashSet<u32>| {
        if !scopes.iter().any(|s| s.contains(&v.0)) {
            hoisted.insert(v.0);
        }
    };
    for stmt in &block.0 {
        match stmt {
            Stmt::Def(v, op) => {
                if matches!(op, Op::FnSlot(..)) {
                    return Err(CodegenError("unbound fn slot".into()));
                }
                for a in operands(op) {
                    check(&a, scopes, hoisted);
                }
                if let Some(top) = scopes.last_mut() {
                    top.insert(v.0);
                }
            }
            Stmt::Store(_, v) | Stmt::SetLast(v) => check(v, scopes, hoisted),
            Stmt::If {
                cond,
                then_body,
                else_body,
            } => {
                check(cond, scopes, hoisted);
                find_hoisted(then_body, scopes, hoisted, true)?;
                find_hoisted(else_body, scopes, hoisted, true)?;
            }
        }
    }
    if new_scope {
        scopes.pop();
    }
    Ok(())
}

struct Gen<'a> {
    program: &'a Program,
    out: String,
    hoisted: HashSet<u32>,
    indent: usize,
}

impl Gen<'_> {
    fn line(&mut self, text: &str) {
        for _ in 0..self.indent {
            self.out.push_str("    ");
        }
        self.out.push_str(text);
        self.out.push('\n');
    }

    fn slot(&self, p: Predef) -> Option<usize> {
        self.program.predef(p).map(|v| usize::from(v.0))
    }

    fn bail_fn(&mut self, test: BailoutTest) {
        let escaped = match test {
            BailoutTest::Mod => "x2 + y2 >= b",
            BailoutTest::Real => "x2 >= b",
            BailoutTest::Imag => "y2 >= b",
            BailoutTest::Or => "x2 >= b || y2 >= b",
            BailoutTest::And => "x2 >= b && y2 >= b",
            BailoutTest::Manh => "(abs(a.x) + abs(a.y)) * (abs(a.x) + abs(a.y)) >= b",
            BailoutTest::Manr => "(a.x + a.y) * (a.x + a.y) >= b",
        };
        let _ = write!(
            self.out,
            "// `{}` bailout test: true while `a` is inside.\n\
             fn bail_continue(a: vec2<f32>) -> bool {{\n    \
                 let b = params.bailout;\n    \
                 let x2 = a.x * a.x;\n    \
                 let y2 = a.y * a.y;\n    \
                 return !({escaped});\n\
             }}\n\n",
            test.name()
        );
        let measure = match test {
            BailoutTest::Mod | BailoutTest::And => "x2 + y2",
            BailoutTest::Real => "x2",
            BailoutTest::Imag => "y2",
            BailoutTest::Or => "select(y2, x2, x2 > y2)",
            BailoutTest::Manh => "(abs(a.x) + abs(a.y)) * (abs(a.x) + abs(a.y))",
            BailoutTest::Manr => "(a.x + a.y) * (a.x + a.y)",
        };
        let _ = write!(
            self.out,
            "// Fractint's fmodtest(): the bailout test's measure of `a`.\n\
             fn fmod_measure(a: vec2<f32>) -> f32 {{\n    \
                 let x2 = a.x * a.x;\n    \
                 let y2 = a.y * a.y;\n    \
                 return {measure};\n\
             }}\n\n"
        );
    }

    fn var_init(&self, kind: VarKind) -> String {
        let p = match kind {
            VarKind::User => return "vec2<f32>(0.0, 0.0)".into(),
            VarKind::Predef(p) => p,
        };
        match p {
            Predef::Pixel => "pixel".into(),
            Predef::P1 => "params.p1".into(),
            Predef::P2 => "params.p2".into(),
            Predef::P3 => "params.p3".into(),
            Predef::P4 => "params.p4".into(),
            Predef::P5 => "params.p5".into(),
            Predef::Pi => "vec2<f32>(F_PI, 0.0)".into(),
            Predef::E => "vec2<f32>(F_E, 0.0)".into(),
            Predef::WhiteSq => "vec2<f32>(f32((abs_col + abs_row) & 1u), 0.0)".into(),
            Predef::ScrnPix => "vec2<f32>(f32(abs_col), f32(abs_row))".into(),
            Predef::ScrnMax => "params.scrnmax".into(),
            Predef::MaxIt => "vec2<f32>(f32(params.max_iter), 0.0)".into(),
            Predef::IsMand => "vec2<f32>(params.ismand, 0.0)".into(),
            Predef::Center => "params.frame_center".into(),
            Predef::MagXMag => "params.magxmag".into(),
            Predef::RotSkew => "params.rotskew".into(),
            Predef::Bailout => "vec2<f32>(params.bailout, 0.0)".into(),
            Predef::Z | Predef::LastSqr | Predef::Rand | Predef::Root => {
                "vec2<f32>(0.0, 0.0)".into()
            }
        }
    }

    fn call(f: Func, a: &str) -> String {
        let named = |n: &str| format!("{n}({a})");
        match f {
            Func::Sin => named("c_sin"),
            Func::Cosxx => named("c_cosxx"),
            Func::Sinh => named("c_sinh"),
            Func::Cosh => named("c_cosh"),
            Func::Exp => named("c_exp"),
            Func::Log => named("c_log"),
            Func::Sqr => named("c_sqr"),
            Func::Recip => named("c_recip"),
            Func::Ident => a.to_string(),
            Func::Cos => named("c_cos"),
            Func::Tan => named("c_tan"),
            Func::Tanh => named("c_tanh"),
            Func::Cotan => named("c_cotan"),
            Func::Cotanh => named("c_cotanh"),
            Func::Flip => format!("{a}.yx"),
            Func::Conj => format!("vec2<f32>({a}.x, -{a}.y)"),
            Func::Zero => "vec2<f32>(0.0, 0.0)".into(),
            Func::Asin => named("c_asin"),
            Func::Asinh => named("c_asinh"),
            Func::Acos => named("c_acos"),
            Func::Acosh => named("c_acosh"),
            Func::Atan => named("c_atan"),
            Func::Atanh => named("c_atanh"),
            Func::Cabs => named("c_cabs"),
            Func::Abs => named("abs"),
            Func::Sqrt => named("c_sqrt"),
            Func::Floor => named("floor"),
            Func::Ceil => named("ceil"),
            Func::Trunc => named("trunc"),
            Func::Round => named("c_round"),
            Func::One => "vec2<f32>(1.0, 0.0)".into(),
            Func::Real => format!("vec2<f32>({a}.x, 0.0)"),
            Func::Imag => format!("vec2<f32>({a}.y, 0.0)"),
        }
    }

    fn expr(&self, op: &Op) -> String {
        let t = |v: &Val| format!("t{}", v.0);
        match op {
            Op::Const(c) => format!("vec2<f32>({}, {})", f32_literal(c.re), f32_literal(c.im)),
            Op::Load(var) => format!("v{}", var.0),
            Op::Neg(a) => format!("-{}", t(a)),
            Op::Mod(a) => format!("c_mod({})", t(a)),
            Op::Call(f, a) => Self::call(*f, &t(a)),
            // Rejected by find_hoisted.
            Op::FnSlot(_, a) => t(a),
            Op::Bin(op, a, b) => {
                let (a, b) = (t(a), t(b));
                match op {
                    BinOp::Add => format!("{a} + {b}"),
                    BinOp::Sub => format!("{a} - {b}"),
                    BinOp::Mul => format!("c_mul({a}, {b})"),
                    BinOp::Div => format!("c_div({a}, {b})"),
                    BinOp::Pow => format!("c_pow({a}, {b})"),
                    BinOp::Lt => format!("c_bool({a}.x < {b}.x)"),
                    BinOp::Le => format!("c_bool({a}.x <= {b}.x)"),
                    BinOp::Gt => format!("c_bool({a}.x > {b}.x)"),
                    BinOp::Ge => format!("c_bool({a}.x >= {b}.x)"),
                    BinOp::Eq => format!("c_bool({a}.x == {b}.x)"),
                    BinOp::Ne => format!("c_bool({a}.x != {b}.x)"),
                    BinOp::And => format!("c_bool({a}.x != 0.0 && {b}.x != 0.0)"),
                    BinOp::Or => format!("c_bool({a}.x != 0.0 || {b}.x != 0.0)"),
                }
            }
            Op::Srand(a) => format!("c_srand({}, &rng)", t(a)),
            Op::BailTest(a) => format!("c_bool(bail_continue({}))", t(a)),
        }
    }

    fn block(&mut self, block: &Block) {
        for stmt in &block.0 {
            match stmt {
                Stmt::Def(v, op) => {
                    let e = self.expr(op);
                    if self.hoisted.contains(&v.0) {
                        self.line(&format!("t{} = {e};", v.0));
                    } else {
                        self.line(&format!("let t{} = {e};", v.0));
                    }
                    if matches!(op, Op::Srand(_)) {
                        if let Some(r) = self.slot(Predef::Rand) {
                            self.line(&format!("v{r} = t{};", v.0));
                        }
                    }
                }
                Stmt::Store(var, v) => self.line(&format!("v{} = t{};", var.0, v.0)),
                Stmt::SetLast(v) => self.line(&format!("last = t{};", v.0)),
                Stmt::If {
                    cond,
                    then_body,
                    else_body,
                } => {
                    self.line(&format!("if (t{}.x != 0.0) {{", cond.0));
                    self.indent += 1;
                    self.block(then_body);
                    self.indent -= 1;
                    if else_body.0.is_empty() {
                        self.line("}");
                    } else {
                        self.line("} else {");
                        self.indent += 1;
                        self.block(else_body);
                        self.indent -= 1;
                        self.line("}");
                    }
                }
            }
        }
    }

    fn renew_rand(&mut self) {
        if !self.program.uses_random() {
            return;
        }
        match self.slot(Predef::Rand) {
            Some(r) => self.line(&format!("v{r} = next_pair(&rng);")),
            None => self.line("_ = next_pair(&rng);"),
        }
    }

    fn main(&mut self, options: ShaderOptions) {
        let p = self.program;
        let inside = options.inside_track;
        let outside = options.outside_track;
        let star = inside == InsideTrack::StarTrail;
        let fmod = inside == InsideTrack::Proximity || outside == OutsideTrack::Proximity;
        self.out.push_str("@compute @workgroup_size(8, 8, 1)\n");
        self.out
            .push_str("fn main(@builtin(global_invocation_id) gid: vec3<u32>) {\n");
        // A dispatch covers rows from `row_offset` and columns from
        // `col_offset` on (bands, and strips a pan exposes); `origin` is
        // where this image sits in the whole picture (export tiles).
        self.line("let col = gid.x + params.col_offset;");
        self.line("let row = gid.y + params.row_offset;");
        self.line("if (col >= params.size.x || col >= params.col_end || row >= params.size.y || row >= params.row_end) {");
        self.line("    return;");
        self.line("}");
        self.line("let abs_col = col + params.origin.x;");
        self.line("let abs_row = row + params.origin.y;");
        self.line("let index = row * params.size.x + col;");
        self.line("let pixel = pixel_coord(col, row);");
        self.line(
            "if ((params.options & OPT_INTERIOR_SHORTCUT) != 0u && in_cardioid_or_bulb(pixel)) {",
        );
        self.line(
            "    records[index] = Record(-1.0, 0.0, 0.0, FLAG_MAX_ITER | FLAG_INTERIOR_SHORTCUT | count_bits(params.max_iter));",
        );
        self.line("    return;");
        self.line("}");
        for (i, info) in p.vars.iter().enumerate() {
            let init = self.var_init(info.kind);
            let name = sanitize_comment(&info.name);
            self.line(&format!("var v{i}: vec2<f32> = {init}; // {name}"));
        }
        let mut hoisted: Vec<u32> = self.hoisted.iter().copied().collect();
        hoisted.sort_unstable();
        for v in hoisted {
            self.line(&format!("var t{v}: vec2<f32>;"));
        }
        self.line("var rng = pixel_state(params.rand_seed, abs_col, abs_row);");
        self.renew_rand();
        self.line("var last = vec2<f32>(0.0, 0.0);");
        self.line("// initialization");
        self.block(&p.init);
        let z_slot = self.slot(Predef::Z);
        let z = z_slot.map_or("vec2<f32>(0.0, 0.0)".into(), |i| format!("v{i}"));

        // Orbit state for the coloring modes (Fractint's StandardFractal).
        if outside == OutsideTrack::Distance {
            self.line(&format!("var last_z = {z};"));
            self.line("var total_dist = 0.0;");
        }
        if fmod {
            self.line("var mem_value = params.proximity;");
        }
        match inside {
            InsideTrack::MinOrbit => {
                self.line("var min_orbit = 100000.0;");
                self.line("var min_index = 0u;");
            }
            InsideTrack::AxisCross => self.line("var hooper = 0u;"),
            InsideTrack::StarTrail => self.line("var tan_table: array<f32, 16>;"),
            InsideTrack::Period => {
                self.line("let period_start = (params.max_iter / 5u) * 4u;");
                self.line("var saved_and = 16u;");
                self.line("var saved_incr = 1u;");
                self.line("var saved_n = 0u;");
                self.line("var saved = vec2<f32>(0.0, 0.0);");
                self.line("var cycle_len = 0u;");
                self.line("var period_found = false;");
            }
            InsideTrack::FinalZ | InsideTrack::Proximity => {}
        }

        self.line("var n = 0u;");
        self.line("var escaped = false;");
        self.line("loop {");
        self.indent += 1;
        self.line("if (n + 1u >= params.max_iter) {");
        self.line("    break;");
        self.line("}");
        self.line("n = n + 1u;");
        self.renew_rand();
        self.line("last = vec2<f32>(0.0, 0.0);");
        self.block(&p.body);
        if !star {
            self.line("if (last.x == 0.0) {");
            self.line("    escaped = true;");
            self.line("    break;");
            self.line("}");
        }
        let tracking = inside != InsideTrack::FinalZ || outside != OutsideTrack::FinalZ;
        if tracking {
            self.line(&format!("var zt = {z};"));
        }
        match inside {
            InsideTrack::StarTrail => {
                self.line("if (n < 16u) {");
                self.line("    zt = vec2<f32>(clamp_star(zt.x), clamp_star(zt.y));");
                if let Some(i) = z_slot {
                    self.line(&format!("    v{i} = zt;"));
                }
                self.line("    tan_table[n - 1u] = zt.y / (zt.x + 0.000001);");
                self.line("}");
            }
            InsideTrack::AxisCross => {
                self.line("if (abs(zt.x) < params.proximity) {");
                self.line("    hooper = 1u;");
                self.line("    break;");
                self.line("} else if (abs(zt.y) < params.proximity) {");
                self.line("    hooper = 2u;");
                self.line("    break;");
                self.line("}");
            }
            InsideTrack::MinOrbit => {
                self.line("let mag = zt.x * zt.x + zt.y * zt.y;");
                self.line("if (mag < min_orbit) {");
                self.line("    min_orbit = mag;");
                self.line("    min_index = n + 1u;");
                self.line("}");
            }
            _ => {}
        }
        if fmod {
            self.line("let fm = fmod_measure(zt);");
            self.line("if (fm < params.proximity) {");
            self.line("    mem_value = fm;");
            self.line("}");
        }
        if outside == OutsideTrack::Distance {
            self.line("let dd = last_z - zt;");
            self.line("total_dist = total_dist + sqrt(dd.x * dd.x + dd.y * dd.y);");
            self.line("last_z = zt;");
        }
        if inside == InsideTrack::Period {
            self.line("if (n > period_start) {");
            self.line("    if ((n & saved_and) == 0u) {");
            self.line("        saved = zt;");
            self.line("        saved_n = n;");
            self.line("        saved_incr = saved_incr - 1u;");
            self.line("        if (saved_incr == 0u) {");
            self.line("            saved_and = (saved_and << 1u) + 1u;");
            self.line("            saved_incr = params.period_incr;");
            self.line("        }");
            self.line("    } else if (abs(saved.x - zt.x) < params.closenuff && abs(saved.y - zt.y) < params.closenuff) {");
            self.line("        cycle_len = n - saved_n;");
            self.line("        period_found = true;");
            self.line("        break;");
            self.line("    }");
            self.line("}");
        }
        self.indent -= 1;
        self.line("}");

        let root = self
            .slot(Predef::Root)
            .map_or("0.0".into(), |i| format!("v{i}.x"));
        self.line(&format!("let z_end = {z};"));
        self.line(&format!("let root = {root};"));
        self.line("if (!escaped) {");
        self.indent += 1;
        let (inside_data, period) = match inside {
            InsideTrack::FinalZ => ("z_end".to_string(), "false"),
            InsideTrack::MinOrbit => ("vec2<f32>(min_orbit, f32(min_index))".into(), "false"),
            InsideTrack::AxisCross => ("vec2<f32>(f32(hooper), 0.0)".into(), "false"),
            InsideTrack::StarTrail => {
                self.line("var hit = 0u;");
                self.line("for (var i = 1u; i < 16u; i = i + 1u) {");
                self.line("    if (abs(tan_table[0] - tan_table[i]) < 0.05) {");
                self.line("        hit = i;");
                self.line("        break;");
                self.line("    }");
                self.line("}");
                ("vec2<f32>(f32(hit), 0.0)".into(), "false")
            }
            InsideTrack::Period => ("vec2<f32>(f32(cycle_len), 0.0)".into(), "period_found"),
            InsideTrack::Proximity => ("vec2<f32>(mem_value, 0.0)".into(), "false"),
        };
        self.line(&format!(
            "records[index] = inside_record({inside_data}, root, {period});"
        ));
        self.line("return;");
        self.indent -= 1;
        self.line("}");
        let outside_data = match outside {
            OutsideTrack::FinalZ => "z_end",
            OutsideTrack::Distance => "vec2<f32>(total_dist, 0.0)",
            OutsideTrack::Proximity => "vec2<f32>(mem_value, 0.0)",
        };
        match z_slot {
            Some(zi) if options.smooth => {
                self.line("// a few more steps so smooth colouring sees a large |z|");
                self.line("var extra = 0u;");
                self.line("loop {");
                self.indent += 1;
                self.line(&format!(
                    "if (!(extra < SMOOTH_EXTRA_STEPS && v{zi}.x * v{zi}.x + v{zi}.y * v{zi}.y < SMOOTH_TARGET)) {{"
                ));
                self.line("    break;");
                self.line("}");
                self.line(&format!("let z_before = v{zi};"));
                self.block(&p.body);
                self.line(&format!(
                    "if (!(v{zi}.x * v{zi}.x + v{zi}.y * v{zi}.y < SMOOTH_LIMIT)) {{"
                ));
                self.line(&format!("    v{zi} = z_before;"));
                self.line("    break;");
                self.line("}");
                self.line("extra = extra + 1u;");
                self.indent -= 1;
                self.line("}");
                self.line(&format!(
                    "records[index] = escaped_record(n, {outside_data}, smooth_count(n + extra, v{zi}), root);"
                ));
            }
            _ => self.line(&format!(
                "records[index] = escaped_record(n, {outside_data}, f32(n), root);"
            )),
        }
        self.out.push_str("}\n");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ff_formula::builtins::BUILTIN_TYPES;
    use ff_formula::fmath;

    fn check(program: &Program, options: ShaderOptions) {
        let wgsl = generate(program, options)
            .unwrap_or_else(|e| panic!("`{}` ({options:?}): {e}", program.name));
        if let Err(e) = validate(&wgsl) {
            panic!("`{}` ({options:?}) does not validate:\n{e}", program.name);
        }
    }

    const MOD_SMOOTH: ShaderOptions = ShaderOptions {
        bailout_test: BailoutTest::Mod,
        smooth: true,
        inside_track: InsideTrack::FinalZ,
        outside_track: OutsideTrack::FinalZ,
    };

    #[test]
    fn prelude_validates_on_its_own() {
        let wgsl = format!(
            "{PRELUDE}\n@compute @workgroup_size(1)\nfn main() {{\n    records[0] = inside_record(vec2<f32>(0.0, 0.0), 0.0, false);\n}}\n"
        );
        validate(&wgsl).expect("prelude validates");
    }

    #[test]
    fn every_builtin_type_generates_valid_wgsl() {
        for t in BUILTIN_TYPES {
            let fns = Func::DEFAULT_FNS;
            for entry in t.entries() {
                let mut fns = fns;
                // Pick fn1 so that `entry` is the variant that runs.
                if let Some(f) = Func::FN_CHOICES.iter().find(|f| {
                    let mut probe = fns;
                    probe[0] = **f;
                    t.entry(&probe) == entry
                }) {
                    fns[0] = *f;
                }
                let program = t.program(&fns).bind_fns(&fns);
                for smooth in [false, true] {
                    check(&program, ShaderOptions::new(BailoutTest::Mod, smooth));
                }
            }
        }
    }

    #[test]
    fn every_function_and_bailout_test_generates_valid_wgsl() {
        let fn_type = ff_formula::builtins::find("fn*fn").expect("fn*fn exists");
        for f in Func::FN_CHOICES {
            let fns = [f, f, f, f];
            check(&fn_type.program(&fns).bind_fns(&fns), MOD_SMOOTH);
        }
        let mandel = ff_formula::builtins::find("mandel").expect("mandel exists");
        let program = mandel
            .program(&Func::DEFAULT_FNS)
            .bind_fns(&Func::DEFAULT_FNS);
        for test in BailoutTest::ALL {
            for smooth in [false, true] {
                check(&program, ShaderOptions::new(test, smooth));
            }
        }
    }

    #[test]
    fn every_orbit_track_generates_valid_wgsl() {
        let insides = [
            InsideTrack::FinalZ,
            InsideTrack::MinOrbit,
            InsideTrack::AxisCross,
            InsideTrack::StarTrail,
            InsideTrack::Period,
            InsideTrack::Proximity,
        ];
        let outsides = [
            OutsideTrack::FinalZ,
            OutsideTrack::Distance,
            OutsideTrack::Proximity,
        ];
        for name in ["mandel", "newtbasin", "fn*fn"] {
            let t = ff_formula::builtins::find(name).expect("type exists");
            let program = t.program(&Func::DEFAULT_FNS).bind_fns(&Func::DEFAULT_FNS);
            for inside_track in insides {
                for outside_track in outsides {
                    for bailout_test in [BailoutTest::Mod, BailoutTest::Or, BailoutTest::Manr] {
                        check(
                            &program,
                            ShaderOptions {
                                bailout_test,
                                smooth: true,
                                inside_track,
                                outside_track,
                            },
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn user_formulas_with_every_feature_generate_valid_wgsl() {
        let text = "\
Everything(XAXIS) {
  z = pixel, c = p1 + p2 * p3 - p4 / p5, k = 0, t = srand(whitesq + scrnpix)
  q = rand + scrnmax + maxit + ismand + center + magxmag + rotskew + pi + e
  if (real(q) > 1)
    k = 1
  elseif (imag(q) < 2 && real(z) != 0)
    k = 2
  else
    k = conj(flip(z)) ^ -2
  endif
  :
  if (|z| <= 2 || k == 3)
    z = fn1(z) * fn2(c) / fn3(k) + fn4(lastsqr)
    m = z
  else
    z = cabs(z) + abs(z) + floor(z) + ceil(z) + trunc(z) + round(z) + sqrt(z)
  endif
  k = k + m, |z| >= 0 && rand < 2 || z > c
  z = -z, z >= (1, -2)
  |z| < 4
}
";
        let file = ff_formula::FrmFile::parse(Some("test.frm"), text);
        let program = file.compile_named("Everything").expect("compiles");
        for f in [Func::Sqr, Func::Sin] {
            let fns = [f, Func::Cosh, Func::Recip, Func::Asinh];
            check(&program.bind_fns(&fns), MOD_SMOOTH);
        }
    }

    #[test]
    fn unbound_slots_are_refused() {
        let fn_type = ff_formula::builtins::find("fn*fn").expect("fn*fn exists");
        let program = fn_type.program(&Func::DEFAULT_FNS);
        assert!(generate(&program, MOD_SMOOTH).is_err());
    }

    /// The WGSL constants must be the very `f32`s the CPU kernels use.
    #[test]
    fn prelude_constants_match_the_cpu_kernels() {
        let mut found = std::collections::HashMap::new();
        for line in PRELUDE.lines() {
            let Some(rest) = line.strip_prefix("const F_") else {
                continue;
            };
            let (name, value) = rest.split_once(": f32 = ").expect("`const F_X: f32 = v;`");
            let value = value.trim_end_matches(';').trim_end_matches('f');
            let v: f32 = value.parse().unwrap_or_else(|e| panic!("F_{name}: {e}"));
            found.insert(name.to_string(), v);
        }
        let mut expected: Vec<(String, f32)> = vec![
            ("PIO2_1".into(), fmath::PIO2_1),
            ("PIO2_2".into(), fmath::PIO2_2),
            ("PIO2_3".into(), fmath::PIO2_3),
            ("TWO_OVER_PI".into(), fmath::TWO_OVER_PI),
            ("LN2_HI".into(), fmath::LN2_HI),
            ("LN2_LO".into(), fmath::LN2_LO),
            ("LOG2E".into(), fmath::LOG2E),
            ("SQRT_HALF".into(), fmath::SQRT_HALF),
            ("TAN_3PI_8".into(), fmath::TAN_3PI_8),
            ("TAN_PI_8".into(), fmath::TAN_PI_8),
            ("PI".into(), fmath::PI),
            ("FRAC_PI_2".into(), fmath::FRAC_PI_2),
            ("FRAC_PI_4".into(), fmath::FRAC_PI_4),
            ("E".into(), std::f32::consts::E),
            ("EXP_MAX".into(), fmath::EXP_MAX),
            ("EXP_MIN".into(), fmath::EXP_MIN),
            ("MIN_POSITIVE".into(), f32::MIN_POSITIVE),
        ];
        let tables: [(&str, &[f32]); 6] = [
            ("SIN", &fmath::SIN_COEF),
            ("COS", &fmath::COS_COEF),
            ("EXP", &fmath::EXP_COEF),
            ("LOG", &fmath::LOG_COEF),
            ("ATAN", &fmath::ATAN_COEF),
            ("SINH", &fmath::SINH_COEF),
        ];
        for (prefix, coefs) in tables {
            for (i, c) in coefs.iter().enumerate() {
                expected.push((format!("{prefix}_{i}"), *c));
            }
        }
        for (name, v) in &expected {
            let got = found
                .get(name)
                .unwrap_or_else(|| panic!("F_{name} missing from the prelude"));
            assert_eq!(
                got.to_bits(),
                v.to_bits(),
                "F_{name}: WGSL {got:?}, Rust {v:?}"
            );
        }
        assert_eq!(
            found.len(),
            expected.len(),
            "prelude has constants the test does not check"
        );
    }

    #[test]
    fn prelude_record_constants_match_ff_core() {
        use ff_core::RecordFlags;
        let want = [
            ("FLAG_ESCAPED", RecordFlags::ESCAPED),
            ("FLAG_MAX_ITER", RecordFlags::MAX_ITER),
            ("FLAG_INTERIOR_SHORTCUT", RecordFlags::INTERIOR_SHORTCUT),
            ("FLAG_PERIOD", RecordFlags::PERIOD),
            ("FLAG_EMPTY", RecordFlags::EMPTY),
            ("ROOT_SHIFT", ff_core::ir::ROOT_SHIFT),
            ("ROOT_MASK", ff_core::ir::ROOT_MASK),
            ("COUNT_SHIFT", ff_core::ir::COUNT_SHIFT),
            ("MAX_COUNT", ff_core::ir::MAX_COUNT),
            ("SMOOTH_EXTRA_STEPS", ff_formula::interp::SMOOTH_EXTRA_STEPS),
        ];
        for (name, v) in want {
            let line = format!("const {name}: u32 = {v}u;");
            assert!(PRELUDE.contains(&line), "prelude lacks `{line}`");
        }
        assert!(PRELUDE.contains("const SMOOTH_TARGET: f32 = 1e10f;"));
        assert_eq!(ff_formula::interp::SMOOTH_TARGET, 1e10);
        assert!(PRELUDE.contains("const SMOOTH_LIMIT: f32 = 1e30f;"));
        assert_eq!(ff_formula::interp::SMOOTH_LIMIT, 1e30);
    }

    #[test]
    fn literals_round_trip_through_f32() {
        assert_eq!(f32_literal(4.0), "4.0f");
        assert_eq!(f32_literal(0.1), "0.1f");
        assert_eq!(f32_literal(1e-38), "1e-38f");
        assert_eq!(f32_literal(1e300), "f_inf()");
        assert_eq!(f32_literal(-1e300), "(-f_inf())");
        assert_eq!(f32_literal(-2.5), "-2.5f");
    }
}
