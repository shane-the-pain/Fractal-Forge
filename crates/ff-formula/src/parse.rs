// SPDX-License-Identifier: GPL-3.0-or-later

//! From tokens to IR.
//!
//! Three steps:
//!
//! 1. [`validate`] applies Fractint's syntax rules token by token and reports the
//!    first violation with its position.
//! 2. The statements are grouped into `if`/`elseif`/`else`/`endif` blocks.
//! 3. Each statement is turned into IR. Expressions follow Fractint's evaluator
//!    exactly rather than a textbook grammar, because its operator precedence
//!    has quirks that formulas rely on: every operation gets a priority (lower
//!    binds tighter) that drops by 15 inside each pair of parentheses and after
//!    each `=`, and an operation takes as its right operand every following
//!    operation of strictly lower priority. So unary minus binds tighter than
//!    `^` (`-z^2` is `(-z)^2`), `^` is left-associative, `&&` and `||` share a
//!    level, and comparisons look at real parts only. The resulting postfix
//!    sequence is run on a symbolic stack that emits SSA values.
//!
//! The value of the last statement executed in the iteration section decides
//! whether iteration continues, so the statements that can be last emit
//! [`Stmt::SetLast`].

use std::collections::HashMap;
use std::ops::Range;

use ff_core::ir::{
    BinOp, Block, Func, Op, Predef, Program, Stmt, Symmetry, Val, Var, VarInfo, VarKind,
};
use ff_core::Complex;

use crate::lexer::{TokKind, Token};
use crate::{FormulaError, Pos};

fn err(pos: Pos, message: impl Into<String>) -> FormulaError {
    FormulaError::at(pos, message)
}

fn describe(kind: &TokKind) -> String {
    match kind {
        TokKind::Num(v) => format!("`{v}`"),
        TokKind::Complex(re, im) => format!("`({re},{im})`"),
        TokKind::Var(n) | TokKind::Func(n) => format!("`{n}`"),
        TokKind::If => "`if`".into(),
        TokKind::ElseIf => "`elseif`".into(),
        TokKind::Else => "`else`".into(),
        TokKind::Endif => "`endif`".into(),
        TokKind::Plus => "`+`".into(),
        TokKind::Minus => "`-`".into(),
        TokKind::Star => "`*`".into(),
        TokKind::Slash => "`/`".into(),
        TokKind::Caret => "`^`".into(),
        TokKind::Assign => "`=`".into(),
        TokKind::Eq => "`==`".into(),
        TokKind::Ne => "`!=`".into(),
        TokKind::Lt => "`<`".into(),
        TokKind::Le => "`<=`".into(),
        TokKind::Gt => "`>`".into(),
        TokKind::Ge => "`>=`".into(),
        TokKind::And => "`&&`".into(),
        TokKind::Or => "`||`".into(),
        TokKind::Bar => "`|`".into(),
        TokKind::LParen => "`(`".into(),
        TokKind::RParen => "`)`".into(),
        TokKind::Sep => "the end of the statement".into(),
        TokKind::Colon => "`:`".into(),
        TokKind::End => "`}`".into(),
    }
}

/// Deepest parenthesis nesting accepted (Fractint allowed 32).
const MAX_DEPTH: usize = 64;

/// Checks Fractint's syntax rules. `tokens` must end with [`TokKind::End`].
pub fn validate(tokens: &[Token]) -> Result<(), FormulaError> {
    use TokKind::*;
    if tokens.first().is_none_or(|t| t.kind == End) {
        let pos = tokens.first().map_or(Pos::START, |t| t.pos);
        return Err(err(pos, "the formula is empty"));
    }
    let mut expecting_arg = true;
    let mut new_statement = true;
    let mut assignment_ok = true;
    // One entry per open parenthesis level: whether a `|` is waiting to close.
    let mut levels: Vec<bool> = vec![false];
    // One entry per open `if`: whether its `else` has been seen.
    let mut ifs: Vec<bool> = Vec::new();
    let mut colon_seen = false;
    let mut prev_var = false;
    for tok in tokens {
        let pos = tok.pos;
        let what = || describe(&tok.kind);
        match &tok.kind {
            Num(_) | Complex(..) | Var(_) | Func(_) | LParen => {
                if !expecting_arg {
                    return Err(err(pos, format!("expected an operator before {}", what())));
                }
                match tok.kind {
                    Var(_) => expecting_arg = false,
                    Num(_) | Complex(..) => {
                        expecting_arg = false;
                        assignment_ok = false;
                    }
                    LParen => {
                        levels.push(false);
                        if levels.len() > MAX_DEPTH {
                            return Err(err(pos, "parentheses are nested too deeply"));
                        }
                        assignment_ok = false;
                    }
                    _ => assignment_ok = false,
                }
                new_statement = false;
            }
            If | ElseIf | Else | Endif => {
                if !new_statement {
                    return Err(err(pos, format!("{} must start a statement", what())));
                }
                match tok.kind {
                    If => ifs.push(false),
                    ElseIf | Else => match ifs.last_mut() {
                        None => {
                            return Err(err(pos, format!("{} without a matching `if`", what())))
                        }
                        Some(true) => {
                            return Err(err(
                                pos,
                                format!("{} after `else`: only `endif` may follow `else`", what()),
                            ))
                        }
                        Some(else_seen) => *else_seen = tok.kind == Else,
                    },
                    _ => {
                        if ifs.pop().is_none() {
                            return Err(err(pos, "`endif` without a matching `if`"));
                        }
                    }
                }
                assignment_ok = false;
            }
            RParen => {
                if levels.len() == 1 {
                    return Err(err(pos, "`)` without a matching `(`"));
                }
                if levels.pop() == Some(true) {
                    return Err(err(pos, "unmatched `|` before `)`"));
                }
                if expecting_arg {
                    return Err(err(pos, "expected a value before `)`"));
                }
                assignment_ok = false;
                new_statement = false;
            }
            Bar => {
                let waiting = levels.last_mut().expect("level 0 always exists");
                if *waiting && expecting_arg {
                    return Err(err(pos, "expected a value before the closing `|`"));
                }
                if !*waiting && !expecting_arg {
                    return Err(err(pos, "expected an operator before `|`"));
                }
                *waiting = !*waiting;
                assignment_ok = false;
                new_statement = false;
            }
            Assign => {
                if !(assignment_ok && prev_var) {
                    return Err(err(
                        pos,
                        "`=` must follow a variable at the start of a statement (use `==` to compare)",
                    ));
                }
                expecting_arg = true;
            }
            Minus => {
                expecting_arg = true;
                assignment_ok = false;
                new_statement = false;
            }
            Plus | Star | Slash | Caret | Eq | Ne | Lt | Le | Gt | Ge | And | Or => {
                if expecting_arg {
                    return Err(err(pos, format!("expected a value before {}", what())));
                }
                expecting_arg = true;
                assignment_ok = false;
                new_statement = false;
            }
            Sep | Colon | End => {
                if levels.len() > 1 {
                    return Err(err(pos, format!("missing `)` before {}", what())));
                }
                if levels[0] {
                    return Err(err(pos, format!("unmatched `|` before {}", what())));
                }
                if expecting_arg && !new_statement {
                    return Err(err(pos, format!("expected a value before {}", what())));
                }
                if tok.kind == Colon {
                    if !ifs.is_empty() {
                        return Err(err(
                            pos,
                            "an `if` in the initialization section needs its `endif` before `:`",
                        ));
                    }
                    if colon_seen {
                        return Err(err(pos, "only one `:` is allowed in a formula"));
                    }
                    colon_seen = true;
                }
                if tok.kind == End && !ifs.is_empty() {
                    return Err(err(pos, "`if` without a matching `endif`"));
                }
                expecting_arg = true;
                new_statement = true;
                assignment_ok = true;
            }
        }
        prev_var = matches!(tok.kind, Var(_));
    }
    Ok(())
}

/// A statement or an `if` block.
#[derive(Debug)]
enum Node {
    /// An expression statement: token range, separator excluded.
    Expr(Range<usize>),
    /// `if` and `elseif` conditions (each a statement starting with the keyword)
    /// with their bodies, and the `else` body.
    If {
        branches: Vec<(Range<usize>, Vec<Node>)>,
        else_body: Option<Vec<Node>>,
    },
}

/// Splits validated tokens into statements, by section.
fn statements(tokens: &[Token]) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    let mut init = Vec::new();
    let mut body = Vec::new();
    let mut start = 0;
    for (i, tok) in tokens.iter().enumerate() {
        if matches!(tok.kind, TokKind::Sep | TokKind::Colon | TokKind::End) {
            if i > start {
                body.push(start..i);
            }
            if tok.kind == TokKind::Colon {
                // Everything so far was initialization.
                init = std::mem::take(&mut body);
            }
            start = i + 1;
        }
    }
    (init, body)
}

fn nest(
    tokens: &[Token],
    stmts: &[Range<usize>],
    i: &mut usize,
) -> Result<Vec<Node>, FormulaError> {
    let mut out = Vec::new();
    while let Some(range) = stmts.get(*i) {
        let first = &tokens[range.start];
        match first.kind {
            TokKind::If => {
                *i += 1;
                let mut branches = vec![(range.clone(), nest(tokens, stmts, i)?)];
                let mut else_body = None;
                loop {
                    let Some(next) = stmts.get(*i) else {
                        return Err(err(first.pos, "`if` without a matching `endif`"));
                    };
                    let kind = &tokens[next.start].kind;
                    *i += 1;
                    match kind {
                        TokKind::ElseIf => branches.push((next.clone(), nest(tokens, stmts, i)?)),
                        TokKind::Else => else_body = Some(nest(tokens, stmts, i)?),
                        _ => break, // endif
                    }
                }
                out.push(Node::If {
                    branches,
                    else_body,
                });
            }
            TokKind::ElseIf | TokKind::Else | TokKind::Endif => return Ok(out),
            _ => {
                out.push(Node::Expr(range.clone()));
                *i += 1;
            }
        }
    }
    Ok(out)
}

fn tree(tokens: &[Token], stmts: &[Range<usize>]) -> Result<Vec<Node>, FormulaError> {
    let mut i = 0;
    let nodes = nest(tokens, stmts, &mut i)?;
    if let Some(range) = stmts.get(i) {
        let tok = &tokens[range.start];
        return Err(err(
            tok.pos,
            format!("{} without a matching `if`", describe(&tok.kind)),
        ));
    }
    Ok(nodes)
}

/// One operation of a statement, before ordering.
#[derive(Clone, Debug, PartialEq)]
enum RpnOp {
    LoadVar(String),
    LoadConst(f64, f64),
    Call(String),
    Neg,
    Mod,
    Bin(BinOp),
    Store(String),
    JumpIfFalse,
}

#[derive(Clone, Debug)]
struct PrioOp {
    op: RpnOp,
    prio: i32,
    pos: Pos,
}

/// Fractint's operation list for one statement, with priorities.
fn prioritize(tokens: &[Token]) -> Vec<PrioOp> {
    use TokKind::*;
    let mut ops: Vec<PrioOp> = Vec::with_capacity(tokens.len());
    let mut paren: i32 = 0;
    let mut equals: i32 = 0;
    let mut mod_flag: i32 = 999;
    let mut mod_stack: Vec<i32> = Vec::new();
    let mut expecting_arg = true;
    // Priorities are Fractint's doubled, which leaves room for one value
    // Fractint never needed: a minus right after `^` (an error there) binds
    // between a load and `^`, so `a^-b` reads as `a^(-b)`.
    for tok in tokens {
        let level = 15 * (paren + equals);
        let after_pow = matches!(
            ops.last(),
            Some(PrioOp {
                op: RpnOp::Bin(BinOp::Pow),
                ..
            })
        );
        let mut push = |op, prio: i32| {
            ops.push(PrioOp {
                op,
                prio: 2 * prio,
                pos: tok.pos,
            })
        };
        match &tok.kind {
            Num(v) => {
                push(RpnOp::LoadConst(*v, 0.0), 1 - level);
                expecting_arg = false;
            }
            Complex(re, im) => {
                push(RpnOp::LoadConst(*re, *im), 1 - level - 15);
                expecting_arg = false;
            }
            Var(name) => {
                push(RpnOp::LoadVar(name.clone()), 1 - level);
                expecting_arg = false;
            }
            Func(name) => {
                push(RpnOp::Call(name.clone()), 1 - level);
                expecting_arg = true;
            }
            If | ElseIf => {
                push(RpnOp::JumpIfFalse, 1);
                expecting_arg = true;
            }
            Else | Endif | Sep | Colon | End => {}
            LParen => paren += 1,
            RParen => paren -= 1,
            Bar => {
                if mod_flag == paren - 1 {
                    paren -= 1;
                    mod_flag = mod_stack.pop().unwrap_or(999);
                } else {
                    mod_stack.push(mod_flag);
                    push(RpnOp::Mod, 2 - level);
                    mod_flag = paren;
                    paren += 1;
                }
            }
            Minus if expecting_arg && after_pow => {
                ops.push(PrioOp {
                    op: RpnOp::Neg,
                    prio: 2 * (2 - level) - 1,
                    pos: tok.pos,
                });
            }
            Minus if expecting_arg => push(RpnOp::Neg, 2 - level),
            Assign => {
                if let Some(last) = ops.last_mut() {
                    if let RpnOp::LoadVar(name) = &last.op {
                        last.op = RpnOp::Store(name.clone());
                        last.prio = 2 * (5 - level);
                    }
                }
                equals += 1;
                expecting_arg = true;
            }
            other => {
                let (op, prio) = match other {
                    Or => (BinOp::Or, 7),
                    And => (BinOp::And, 7),
                    Eq => (BinOp::Eq, 6),
                    Ne => (BinOp::Ne, 6),
                    Lt => (BinOp::Lt, 6),
                    Le => (BinOp::Le, 6),
                    Gt => (BinOp::Gt, 6),
                    Ge => (BinOp::Ge, 6),
                    Plus => (BinOp::Add, 4),
                    Minus => (BinOp::Sub, 4),
                    Star => (BinOp::Mul, 3),
                    Slash => (BinOp::Div, 3),
                    _ => (BinOp::Pow, 2), // Caret
                };
                push(RpnOp::Bin(op), prio - level);
                expecting_arg = true;
            }
        }
    }
    ops
}

/// Fractint's ordering: each operation is emitted after every following
/// operation of strictly lower priority (written without recursion, so deeply
/// nested input cannot overflow the stack).
fn postfix_order(ops: &[PrioOp]) -> Vec<usize> {
    let n = ops.len();
    let mut out = Vec::with_capacity(n);
    let mut pending: Vec<usize> = Vec::new();
    let mut next = 0;
    while next < n {
        pending.push(next);
        next += 1;
        while let Some(&this) = pending.last() {
            if next < n && ops[this].prio > ops[next].prio {
                pending.push(next);
                next += 1;
            } else {
                out.push(this);
                pending.pop();
            }
        }
    }
    out
}

/// Builds the IR for one formula.
struct Lowerer<'t> {
    tokens: &'t [Token],
    builtin: bool,
    vars: Vec<VarInfo>,
    var_map: HashMap<String, Var>,
    next_val: u32,
    fn_slots: u8,
    reads_lastsqr: bool,
}

/// The symbolic evaluation stack. The bottom entry stands for the previous
/// statement's value, which Fractint leaves under each statement; `None` means
/// it is unknown and reads as zero.
type SymStack = Vec<Option<Val>>;

impl Lowerer<'_> {
    fn val(&mut self) -> Val {
        let v = Val(self.next_val);
        self.next_val += 1;
        v
    }

    fn def(&mut self, out: &mut Vec<Stmt>, op: Op) -> Val {
        let v = self.val();
        out.push(Stmt::Def(v, op));
        v
    }

    fn var(&mut self, name: &str) -> Var {
        if let Some(&v) = self.var_map.get(name) {
            return v;
        }
        let kind = match Predef::from_name(name, self.builtin) {
            Some(p) => VarKind::Predef(p),
            None => VarKind::User,
        };
        let v = Var(self.vars.len() as u16);
        self.vars.push(VarInfo {
            name: name.to_string(),
            kind,
        });
        self.var_map.insert(name.to_string(), v);
        v
    }

    fn materialize(&mut self, out: &mut Vec<Stmt>, slot: Option<Val>) -> Val {
        match slot {
            Some(v) => v,
            None => self.def(out, Op::Const(Complex::ZERO)),
        }
    }

    fn pop(
        &mut self,
        out: &mut Vec<Stmt>,
        stack: &mut SymStack,
        pos: Pos,
    ) -> Result<Val, FormulaError> {
        let slot = stack
            .pop()
            .ok_or_else(|| err(pos, "this operator is missing an operand"))?;
        Ok(self.materialize(out, slot))
    }

    fn top(&mut self, out: &mut Vec<Stmt>, stack: &mut SymStack) -> Option<Val> {
        let slot = *stack.last()?;
        let v = self.materialize(out, slot);
        *stack.last_mut().expect("checked above") = Some(v);
        Some(v)
    }

    /// Runs `order` (indices into `ops`) on `stack`, emitting IR into `out`.
    /// Stops after a jump and returns how many entries of `order` it consumed.
    fn run(
        &mut self,
        out: &mut Vec<Stmt>,
        ops: &[PrioOp],
        order: &[usize],
        stack: &mut SymStack,
    ) -> Result<(usize, bool), FormulaError> {
        for (k, &i) in order.iter().enumerate() {
            let PrioOp { op, pos, .. } = &ops[i];
            let pos = *pos;
            let result = match op {
                RpnOp::LoadVar(name) => {
                    let var = self.var(name);
                    Op::Load(var)
                }
                RpnOp::LoadConst(re, im) => Op::Const(Complex::new(*re, *im)),
                RpnOp::Neg => Op::Neg(self.pop(out, stack, pos)?),
                RpnOp::Mod => Op::Mod(self.pop(out, stack, pos)?),
                RpnOp::Bin(op) => {
                    let b = self.pop(out, stack, pos)?;
                    let a = self.pop(out, stack, pos)?;
                    Op::Bin(*op, a, b)
                }
                RpnOp::Call(name) => {
                    let a = self.pop(out, stack, pos)?;
                    match name.as_str() {
                        "fn1" | "fn2" | "fn3" | "fn4" => {
                            let slot = name.as_bytes()[2] - b'1';
                            self.fn_slots = self.fn_slots.max(slot + 1);
                            Op::FnSlot(slot, a)
                        }
                        "srand" => Op::Srand(a),
                        "bailtest" if self.builtin => Op::BailTest(a),
                        "sqr" => {
                            let v = self.def(out, Op::Call(Func::Sqr, a));
                            if self.reads_lastsqr {
                                let m = self.def(out, Op::Mod(a));
                                let ls = self.var("lastsqr");
                                out.push(Stmt::Store(ls, m));
                            }
                            stack.push(Some(v));
                            continue;
                        }
                        other => match Func::callable(other, self.builtin) {
                            Some(f) => Op::Call(f, a),
                            None => {
                                return Err(err(pos, format!("`{other}` is not a known function")))
                            }
                        },
                    }
                }
                RpnOp::Store(name) => {
                    let var = self.var(name);
                    let v = self
                        .top(out, stack)
                        .ok_or_else(|| err(pos, "nothing to assign"))?;
                    out.push(Stmt::Store(var, v));
                    continue;
                }
                RpnOp::JumpIfFalse => return Ok((k + 1, true)),
            };
            let v = self.def(out, result);
            stack.push(Some(v));
        }
        Ok((order.len(), false))
    }

    fn statement_ops(&self, range: &Range<usize>) -> (Vec<PrioOp>, Vec<usize>) {
        let ops = prioritize(&self.tokens[range.clone()]);
        let order = postfix_order(&ops);
        (ops, order)
    }

    fn statement_value(
        &mut self,
        out: &mut Vec<Stmt>,
        stack: &mut SymStack,
        range: &Range<usize>,
    ) -> Result<Val, FormulaError> {
        self.top(out, stack)
            .ok_or_else(|| err(self.tokens[range.start].pos, "this statement has no value"))
    }

    fn lower_expr(
        &mut self,
        out: &mut Vec<Stmt>,
        range: &Range<usize>,
        prev: Option<Val>,
        tail: bool,
    ) -> Result<Val, FormulaError> {
        let (ops, order) = self.statement_ops(range);
        let mut stack: SymStack = vec![prev];
        self.run(out, &ops, &order, &mut stack)?;
        let v = self.statement_value(out, &mut stack, range)?;
        if tail {
            out.push(Stmt::SetLast(v));
        }
        Ok(v)
    }

    fn lower_if(
        &mut self,
        out: &mut Vec<Stmt>,
        branches: &[(Range<usize>, Vec<Node>)],
        else_body: Option<&[Node]>,
        tail: bool,
        prev: Option<Val>,
    ) -> Result<(), FormulaError> {
        let (range, body) = &branches[0];
        let (ops, order) = self.statement_ops(range);
        let mut stack: SymStack = vec![prev];
        let (used, jumped) = self.run(out, &ops, &order, &mut stack)?;
        if !jumped {
            return Err(err(self.tokens[range.start].pos, "malformed condition"));
        }
        let cond = self.statement_value(out, &mut stack, range)?;
        if tail {
            out.push(Stmt::SetLast(cond));
        }
        // Operations of the condition statement after the jump (as in
        // `if (a) && (b)`) run only when the jump is not taken.
        let mut then_out = Vec::new();
        let rest = &order[used..];
        let mut then_prev = cond;
        if !rest.is_empty() {
            self.run(&mut then_out, &ops, rest, &mut stack)?;
            then_prev = self.statement_value(&mut then_out, &mut stack, range)?;
            if tail {
                then_out.push(Stmt::SetLast(then_prev));
            }
        }
        let then_block = self.lower_block(body, tail, Some(then_prev))?;
        then_out.extend(then_block.0);
        let mut else_out = Vec::new();
        if branches.len() > 1 {
            self.lower_if(&mut else_out, &branches[1..], else_body, tail, Some(cond))?;
        } else if let Some(nodes) = else_body {
            else_out = self.lower_block(nodes, tail, Some(cond))?.0;
        }
        out.push(Stmt::If {
            cond,
            then_body: Block(then_out),
            else_body: Block(else_out),
        });
        Ok(())
    }

    fn lower_block(
        &mut self,
        nodes: &[Node],
        tail: bool,
        mut prev: Option<Val>,
    ) -> Result<Block, FormulaError> {
        let mut out = Vec::new();
        for (i, node) in nodes.iter().enumerate() {
            let is_tail = tail && i + 1 == nodes.len();
            prev = match node {
                Node::Expr(range) => Some(self.lower_expr(&mut out, range, prev, is_tail)?),
                Node::If {
                    branches,
                    else_body,
                } => {
                    self.lower_if(&mut out, branches, else_body.as_deref(), is_tail, prev)?;
                    None
                }
            };
        }
        Ok(Block(out))
    }
}

/// Compiles a formula body (tokens ending with [`TokKind::End`]) to IR.
pub fn compile(
    name: &str,
    symmetry: Symmetry,
    tokens: &[Token],
    builtin: bool,
) -> Result<Program, FormulaError> {
    validate(tokens)?;
    let (init_stmts, body_stmts) = statements(tokens);
    let init_nodes = tree(tokens, &init_stmts)?;
    let body_nodes = tree(tokens, &body_stmts)?;
    let reads_lastsqr = tokens
        .iter()
        .any(|t| matches!(&t.kind, TokKind::Var(n) if n == "lastsqr"));
    let mut lw = Lowerer {
        tokens,
        builtin,
        vars: Vec::new(),
        var_map: HashMap::new(),
        next_val: 0,
        fn_slots: 0,
        reads_lastsqr,
    };
    let init = lw.lower_block(&init_nodes, false, None)?;
    let body = lw.lower_block(&body_nodes, true, None)?;
    // Colouring reads the final `z`, so every program has the slot.
    lw.var("z");
    Ok(Program {
        name: name.to_string(),
        vars: lw.vars,
        num_vals: lw.next_val,
        init,
        body,
        symmetry,
        fn_slots: lw.fn_slots,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::tokenize;

    fn ir(src: &str) -> String {
        let toks = tokenize(src, 0, Pos::START, false).unwrap();
        compile("t", Symmetry::None, &toks, false)
            .unwrap_or_else(|e| panic!("{e}"))
            .to_string()
    }

    fn fails(src: &str) -> FormulaError {
        let toks = tokenize(src, 0, Pos::START, false).unwrap();
        compile("t", Symmetry::None, &toks, false).unwrap_err()
    }

    /// The postfix form of an expression statement, using variable names.
    fn postfix(src: &str) -> String {
        let toks = tokenize(src, 0, Pos::START, false).unwrap();
        let body = &toks[..toks.len() - 1];
        let ops = prioritize(body);
        postfix_order(&ops)
            .into_iter()
            .map(|i| match &ops[i].op {
                RpnOp::LoadVar(n) => n.clone(),
                RpnOp::LoadConst(re, 0.0) => format!("{re}"),
                RpnOp::LoadConst(re, im) => format!("({re},{im})"),
                RpnOp::Call(f) => format!("{f}()"),
                RpnOp::Neg => "neg".into(),
                RpnOp::Mod => "mod".into(),
                RpnOp::Bin(op) => op.symbol().into(),
                RpnOp::Store(n) => format!("->{n}"),
                RpnOp::JumpIfFalse => "jof".into(),
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn precedence_matches_fractint() {
        assert_eq!(postfix("a + b * c }"), "a b c * +");
        assert_eq!(postfix("a * b + c }"), "a b * c +");
        assert_eq!(postfix("a - b - c }"), "a b - c -");
        assert_eq!(postfix("a / b * c }"), "a b / c *");
        // `^` is left-associative and binds tighter than `*`.
        assert_eq!(postfix("a ^ b ^ c }"), "a b ^ c ^");
        assert_eq!(postfix("a * b ^ c }"), "a b c ^ *");
        // Unary minus binds tighter than `^`: `-z^2` is `(-z)^2`.
        assert_eq!(postfix("-z ^ 2 }"), "z neg 2 ^");
        assert_eq!(postfix("a * -b }"), "a b neg *");
        assert_eq!(postfix("-sin(z) }"), "z sin() neg");
        // Comparisons are below arithmetic, `&&` and `||` share the lowest level.
        assert_eq!(postfix("a + 1 < b * 2 }"), "a 1 + b 2 * <");
        assert_eq!(postfix("a || b && c }"), "a b || c &&");
        assert_eq!(postfix("a < b == c }"), "a b < c ==");
        // Parentheses and the modulus bars group.
        assert_eq!(postfix("(a + b) * c }"), "a b + c *");
        assert_eq!(postfix("|a + b| * c }"), "a b + mod c *");
        assert_eq!(postfix("|z| ^ 2 }"), "z mod 2 ^");
        // Assignment takes the whole right-hand side and chains.
        assert_eq!(postfix("z = a + b }"), "a b + ->z");
        assert_eq!(postfix("x = y = a * b }"), "a b * ->y ->x");
        assert_eq!(postfix("z = sqr(z) + (1,2) }"), "z sqr() (1,2) + ->z");
        assert_eq!(postfix("if (a < b) }"), "a b < jof");
    }

    #[test]
    fn orphan_minus_quirk() {
        // Fractint applies a minus directly before `|` to the value already on
        // the stack, so `a + -|z|` computes `-a + |z|`.
        assert_eq!(postfix("a + -|z| }"), "a neg z mod +");
        assert_eq!(postfix("x = -|z| }"), "neg z mod ->x");
    }

    #[test]
    fn lowers_a_mandelbrot_formula() {
        let text = ir("z = 0, c = pixel:\n z = z*z + c\n |z| <= 4 }");
        assert_eq!(
            text,
            "program t (NOSYM)\n\
             vars: z pixel c\n\
             init:\n\
             \x20 %0 = const (0.0, 0.0)\n\
             \x20 store z, %0\n\
             \x20 %1 = load pixel\n\
             \x20 store c, %1\n\
             body:\n\
             \x20 %2 = load z\n\
             \x20 %3 = load z\n\
             \x20 %4 = mul %2, %3\n\
             \x20 %5 = load c\n\
             \x20 %6 = add %4, %5\n\
             \x20 store z, %6\n\
             \x20 %7 = load z\n\
             \x20 %8 = mod %7\n\
             \x20 %9 = const (4.0, 0.0)\n\
             \x20 %10 = le %8, %9\n\
             \x20 last %10\n"
        );
    }

    #[test]
    fn no_colon_means_everything_iterates() {
        let text = ir("z = z + 1 }");
        assert!(text.contains("init:\nbody:\n"), "{text}");
    }

    #[test]
    fn if_blocks_and_last_value() {
        let text = ir("z = pixel:\n if (real(z) > 0)\n z = z - 1\n elseif (imag(z) > 0)\n z = z + 1\n else\n z = -z\n endif\n |z| < 4 }");
        // Only the final statement sets the continuation value.
        assert_eq!(text.matches("last").count(), 1, "{text}");
        let tail_if = ir("z = pixel:\n z = z * z\n if (|z| > 4)\n done = 1\n endif }");
        // The condition is the value when the branch is skipped.
        assert!(tail_if.contains("last %"), "{tail_if}");
        assert_eq!(tail_if.matches("last").count(), 2, "{tail_if}");
    }

    #[test]
    fn lastsqr_is_set_by_sqr_when_read() {
        let with = ir("z = pixel:\n z = sqr(z) + pixel\n lastsqr <= 4 }");
        assert!(with.contains("store lastsqr"), "{with}");
        let without = ir("z = pixel:\n z = sqr(z) + pixel\n |z| <= 4 }");
        assert!(!without.contains("lastsqr"), "{without}");
    }

    #[test]
    fn fn_slots_are_counted() {
        let toks = tokenize("z = fn1(z) * fn3(z) }", 0, Pos::START, false).unwrap();
        let p = compile("t", Symmetry::None, &toks, false).unwrap();
        assert_eq!(p.fn_slots, 3);
    }

    #[test]
    fn syntax_errors_point_at_the_token() {
        let cases = [
            ("z = 1 + }", (1, 9), "expected a value"),
            ("z = (1 + 2\n}", (2, 1), "missing `)`"),
            ("z = 1 + 2)\n}", (1, 10), "without a matching `(`"),
            ("z = |z + 1\n}", (2, 1), "unmatched `|`"),
            ("z |z|\n}", (1, 3), "expected an operator"),
            ("z + 1 = 2 }", (1, 7), "`=` must follow a variable"),
            ("1 = 2 }", (1, 3), "`=` must follow a variable"),
            (
                "z = 1\n if (z)\n z = 2\n}",
                (4, 1),
                "without a matching `endif`",
            ),
            ("endif\n }", (1, 1), "`endif` without"),
            (
                "if (z)\n else\n elseif (z)\n endif }",
                (3, 2),
                "only `endif`",
            ),
            (
                "if (z)\n z = 1:\n endif }",
                (2, 7),
                "needs its `endif` before `:`",
            ),
            ("z = 1: z = 2: z = 3 }", (1, 13), "only one `:`"),
            ("z = (1) if (z)\n endif }", (1, 9), "must start a statement"),
            ("}", (1, 1), "empty"),
        ];
        for (src, (line, col), msg) in cases {
            let e = fails(src);
            assert!(e.message.contains(msg), "{src:?}: {e}");
            assert_eq!((e.pos.line, e.pos.col), (line, col), "{src:?}: {e}");
        }
    }

    #[test]
    fn lenient_where_fractint_was_strict() {
        // Fractint rejected a minus right after `^`; it reads as `a^(-b)`.
        assert_eq!(postfix("a ^ -b }"), "a b neg ^");
        assert_eq!(postfix("a ^ -b * c }"), "a b neg ^ c *");
        assert_eq!(postfix("a ^ -b ^ c }"), "a b neg ^ c ^");
        assert_eq!(postfix("a * b ^ -c }"), "a b c neg ^ *");
        ir("z = z ^ -1 }");
    }

    #[test]
    fn deep_nesting_is_rejected_not_overflowed() {
        let src = format!("z = {}1{} }}", "(".repeat(100), ")".repeat(100));
        assert!(fails(&src).message.contains("nested too deeply"));
        let long = format!("z = {}1 }}", "-".repeat(10_000));
        ir(&long);
    }
}
