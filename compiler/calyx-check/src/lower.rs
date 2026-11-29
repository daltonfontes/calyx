//! Lowering: fills the IR with what the runtime evaluates.
//!
//! Runs only on programs without errors, so it can assume every name
//! resolves and every call is well formed. Names become indices, arguments
//! follow the order of the parameters, prompt templates are split into text
//! and `{paths}`, and each prompt gets the JSON Schema of its answer.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use calyx_ir::{self as ir, Effect, NodeId, Part, PromptPart};
use calyx_syntax::ast::{
    Arg, Decl, DefDecl, DefStmt, EntityDecl, Expr, ExprKind, GraphDecl, Ident, OnLimit, OnNone,
    PolicyDecl, Program, RuleKind, Stmt, StrLit, ToolDecl, TypeDecl, TypeExpr, TypeKind,
};

/// `compact with p` without `at`: compact above this many tokens, which
/// fits the context of the models Calyx is used with, with room for a turn.
pub const COMPACT_AT: u64 = 32_000;

pub fn lower(program: &Program, out: &mut ir::Program) {
    let mut cx = Lower {
        models: HashMap::new(),
        routers: HashMap::new(),
        tools: HashMap::new(),
        prompts: HashMap::new(),
        types: HashMap::new(),
        variants: HashMap::new(),
        entities: HashMap::new(),
        defs: HashMap::new(),
        skills: HashMap::new(),
        graphs: out
            .graphs
            .iter()
            .enumerate()
            .map(|(i, g)| {
                let params = g.params.iter().map(|(n, _)| n.clone()).collect();
                (g.name.clone(), (i, params))
            })
            .collect(),
    };
    for d in &program.decls {
        match d {
            Decl::Model(m) => {
                cx.models.insert(&m.name.name, out.models.len());
                out.models.push(ir::Model {
                    name: m.name.name.clone(),
                    id: m.model_id.clone(),
                    max_output: m.max_output,
                });
            }
            Decl::Type(t) => {
                cx.types.insert(&t.name.name, t);
                if let TypeKind::Variants(vs) = &t.ty.kind {
                    let enum_like = vs.iter().all(|v| v.fields.is_empty());
                    for v in vs {
                        cx.variants.insert(&v.name.name, enum_like);
                    }
                }
            }
            Decl::Entity(e) => {
                cx.entities.insert(&e.name.name, (cx.entities.len(), e));
            }
            Decl::Def(d) => {
                cx.defs.insert(&d.name.name, (cx.defs.len(), d));
            }
            Decl::Router(r) => {
                cx.routers.insert(&r.name.name, out.routers.len());
                out.routers.push(ir::Router {
                    name: r.name.name.clone(),
                    models: Vec::new(),
                    check: 0,
                });
            }
            Decl::Skill(k) => {
                cx.skills.insert(&k.name.name, out.skills.len());
                out.skills.push(ir::Skill {
                    name: k.name.name.clone(),
                    description: k.description.as_ref().map_or(String::new(), plain_text),
                    text: k.text.as_ref().map_or(String::new(), |t| dedent(&t.text)),
                });
            }
            Decl::Tool(_)
            | Decl::Prompt(_)
            | Decl::Graph(_)
            | Decl::Policy(_)
            | Decl::Eval(_)
            | Decl::Import(_) => {}
        }
    }
    // Tools after types: their argument schemas need them.
    for d in &program.decls {
        if let Decl::Tool(t) = d {
            cx.tools.insert(&t.name.name, (out.tools.len(), t));
            let mut ir_tool = tool(t);
            // A model never provides a sandbox: it is lent by the program.
            let props: Vec<String> = t
                .params
                .iter()
                .filter(|p| p.borrow.is_none())
                .map(|p| {
                    let mut name = String::new();
                    ir_string(&mut name, &p.name.name);
                    format!("{name}:{}", cx.schema(&p.ty, 0))
                })
                .collect();
            let required: Vec<String> = t
                .params
                .iter()
                .filter(|p| p.borrow.is_none())
                .map(|p| {
                    let mut name = String::new();
                    ir_string(&mut name, &p.name.name);
                    name
                })
                .collect();
            if !ir_tool.returns_text && !ir_tool.returns_unit {
                ir_tool.returns = cx.schema(&t.ret, 0);
            }
            ir_tool.schema = format!(
                "{{\"type\":\"object\",\"properties\":{{{}}},\"required\":[{}]}}",
                props.join(","),
                required.join(",")
            );
            out.tools.push(ir_tool);
        }
    }
    // `on_uncertain verify(f(...))` names a tool that may come later.
    for d in &program.decls {
        if let Decl::Tool(t) = d
            && let Some((i, _)) = cx.tools.get(t.name.name.as_str())
        {
            out.tools[*i].on_uncertain = cx.uncertain(t);
            out.tools[*i].compensate = cx.compensate(t);
        }
    }
    // Policies name other tools (`from`) and `def`s, all known by now.
    for d in &program.decls {
        if let Decl::Policy(p) = d
            && let Some((i, t)) = cx.tools.get(p.tool.name.as_str())
        {
            out.tools[*i].policy = Some(cx.policy(p, t));
        }
    }
    for d in &program.decls {
        if let Decl::Prompt(p) = d {
            let params: Vec<String> = p.params.iter().map(|x| x.name.name.clone()).collect();
            cx.prompts
                .insert(&p.name.name, (out.prompts.len(), params.clone()));
            let (schema, wrapped) = if is_text(&p.ret) {
                (None, false)
            } else {
                let s = cx.schema(&p.ret, 0);
                if s.starts_with("{\"type\":\"object\"") {
                    (Some(s), false)
                } else {
                    (
                        Some(format!(
                            "{{\"type\":\"object\",\"properties\":{{\"value\":{s}}},\"required\":[\"value\"]}}"
                        )),
                        true,
                    )
                }
            };
            out.prompts.push(ir::Prompt {
                name: p.name.name.clone(),
                params,
                parts: prompt_parts(&p.template),
                schema,
                wrapped,
            });
        }
    }
    let decls: HashMap<&str, &GraphDecl> = program
        .decls
        .iter()
        .filter_map(|d| match d {
            Decl::Graph(g) => Some((g.name.name.as_str(), g)),
            _ => None,
        })
        .collect();
    for g in &mut out.graphs {
        if let Some(decl) = decls.get(g.name.as_str()) {
            cx.graph(decl, g);
        }
    }
    for d in &program.decls {
        match d {
            Decl::Type(t) if t.message => {
                let named = TypeExpr {
                    kind: TypeKind::Named {
                        name: t.name.clone(),
                        args: Vec::new(),
                        max: None,
                    },
                    span: t.name.span,
                };
                out.messages
                    .push((t.name.name.clone(), cx.schema(&named, 0)));
            }
            Decl::Entity(e) => out.entities.push(cx.entity(e)),
            Decl::Def(f) => out.defs.push(cx.def(f)),
            // Models and defs are all known by now.
            Decl::Router(r) => {
                let i = cx.routers[r.name.name.as_str()];
                out.routers[i].models = r
                    .models
                    .iter()
                    .filter_map(|m| cx.models.get(m.name.as_str()).copied())
                    .collect();
                out.routers[i].check = r
                    .policy
                    .as_ref()
                    .and_then(|(_, c)| cx.defs.get(c.name.as_str()))
                    .map_or(0, |(d, _)| *d);
            }
            _ => {}
        }
    }
    // What a line of an eval's cases must be: the graph's arguments, and
    // what the score expects.
    for d in &program.decls {
        let Decl::Eval(e) = d else { continue };
        let Some(ev) = out.evals.iter_mut().find(|x| x.name == e.name.name) else {
            continue;
        };
        let graph = program.decls.iter().find_map(|d| match d {
            Decl::Graph(g) if g.name.name == e.graph.name => Some(g),
            _ => None,
        });
        let mut props = Vec::new();
        let mut required = Vec::new();
        for p in graph.map_or(&[][..], |g| g.params.as_slice()) {
            let mut name = String::new();
            ir_string(&mut name, &p.name.name);
            props.push(format!("{name}:{}", cx.schema(&p.ty, 0)));
            required.push(name);
        }
        let args = format!(
            "{{\"type\":\"object\",\"properties\":{{{}}},\"required\":[{}]}}",
            props.join(","),
            required.join(",")
        );
        let score = e.score.as_ref().map(|s| s.name.as_str());
        let score_params = score.and_then(|s| {
            cx.defs.get(s).map(|(_, d)| &d.params).or_else(|| {
                program.decls.iter().find_map(|d| match d {
                    Decl::Graph(g) if g.name.name == s => Some(&g.params),
                    _ => None,
                })
            })
        });
        let expected = score_params
            .filter(|ps| ps.len() == 2)
            .map(|ps| cx.schema(&ps[0].ty, 0));
        ev.case_schema = match expected {
            Some(x) => format!(
                "{{\"type\":\"object\",\"properties\":{{\"args\":{args},\"expected\":{x}}},\"required\":[\"args\",\"expected\"]}}"
            ),
            None => format!(
                "{{\"type\":\"object\",\"properties\":{{\"args\":{args}}},\"required\":[\"args\"]}}"
            ),
        };
    }
}

struct Lower<'p> {
    models: HashMap<&'p str, usize>,
    routers: HashMap<&'p str, usize>,
    tools: HashMap<&'p str, (usize, &'p ToolDecl)>,
    prompts: HashMap<&'p str, (usize, Vec<String>)>,
    types: HashMap<&'p str, &'p TypeDecl>,
    /// Every variant, and whether its type has only variants without
    /// fields. Those are their name as values (`"Optimist"`); the others are
    /// records with `kind` (`{"kind": "Rejected", "feedback": ...}`).
    variants: HashMap<&'p str, bool>,
    /// Index in the IR and parameter names.
    graphs: HashMap<String, (usize, Vec<String>)>,
    /// Index in the IR and declaration.
    entities: HashMap<&'p str, (usize, &'p EntityDecl)>,
    defs: HashMap<&'p str, (usize, &'p DefDecl)>,
    skills: HashMap<&'p str, usize>,
}

/// Functions every program has (the checker types them).
const BUILTINS: &[&str] = &[
    "len",
    "take",
    "sum",
    "join",
    "lower",
    "upper",
    "trim",
    "keys",
    "values",
    "get",
    calyx_syntax::MAP,
    calyx_syntax::INDEX,
    calyx_syntax::SLICE,
    "split",
    "replace",
    "starts_with",
    "ends_with",
    "round",
    "abs",
    "min",
    "max",
    "sort",
    "reverse",
    "date",
    "add_days",
    "days_between",
    "weekday",
];

/// The names `stmts` give values to, including inside `if`s.
fn assigned(stmts: &[DefStmt], out: &mut Vec<String>) {
    for s in stmts {
        match s {
            DefStmt::Assign(x, _) => out.push(x.name.clone()),
            DefStmt::If { then, els, .. } => {
                assigned(then, out);
                assigned(els, out);
            }
            DefStmt::Return(_) => {}
        }
    }
}

/// `for each var in list` of a statement, if it has one.
type FanOut = Option<(Ident, Expr)>;

/// Names visible inside a graph.
struct Scope<'a> {
    params: Vec<&'a str>,
    nodes: HashMap<String, NodeId>,
    item: Option<&'a str>,
    /// Names bound by loops and cases, innermost last, with their slots.
    locals: RefCell<Vec<(String, usize)>>,
    /// Slots used so far by the current node.
    slots: Cell<usize>,
    /// In an entity's handler: the state's fields.
    state: Vec<String>,
}

impl Scope<'_> {
    fn bind(&self, name: &str) -> usize {
        let slot = self.slots.get();
        self.slots.set(slot + 1);
        self.locals.borrow_mut().push((name.to_owned(), slot));
        slot
    }

    fn unbind(&self, n: usize) {
        let mut l = self.locals.borrow_mut();
        let keep = l.len() - n;
        l.truncate(keep);
    }
}

impl Lower<'_> {
    fn graph(&self, decl: &GraphDecl, g: &mut ir::Graph) {
        let mut scope = Scope {
            params: decl.params.iter().map(|p| p.name.name.as_str()).collect(),
            nodes: g
                .nodes
                .iter()
                .filter(|n| n.name != "return")
                .map(|n| (n.name.clone(), n.id))
                .collect(),
            item: None,
            locals: RefCell::new(Vec::new()),
            slots: Cell::new(0),
            state: Vec::new(),
        };
        let mut stmts: HashMap<&str, (&FanOut, &Expr)> = HashMap::new();
        let mut ret = None;
        for s in &decl.body {
            match s {
                Stmt::Node {
                    name,
                    fan_out,
                    value,
                } => {
                    stmts.insert(&name.name, (fan_out, value));
                }
                Stmt::Return(e) => ret = Some(e),
                Stmt::Limits(entries) => g.limits = limits(entries),
                // Ordering only: already in the nodes' inputs.
                Stmt::After { .. } | Stmt::Unordered(_) => {}
            }
        }
        for n in &mut g.nodes {
            scope.slots.set(0);
            if n.name == "return" {
                n.value = ret.map(|e| self.expr(e, &scope));
                n.nlocals = scope.slots.get();
                continue;
            }
            let Some((fan_out, value)) = stmts.get(n.name.as_str()) else {
                continue;
            };
            match fan_out {
                Some((var, over)) => {
                    n.over = Some(self.expr(over, &scope));
                    scope.item = Some(var.name.as_str());
                    n.value = Some(self.expr(value, &scope));
                    scope.item = None;
                }
                None => n.value = Some(self.expr(value, &scope)),
            }
            n.nlocals = scope.slots.get();
        }
        g.rank_nodes();
    }

    fn expr(&self, e: &Expr, scope: &Scope) -> ir::Expr {
        match &e.kind {
            ExprKind::Ident(n) => self.name(n, scope),
            ExprKind::Str(lit) => self.text(lit, scope),
            ExprKind::Int { value, .. } => ir::Expr::Int(*value),
            ExprKind::Float { value, .. } => ir::Expr::Float(*value),
            ExprKind::List(items) => {
                ir::Expr::List(items.iter().map(|i| self.expr(i, scope)).collect())
            }
            ExprKind::Field { base, name } => {
                ir::Expr::Field(Box::new(self.expr(base, scope)), name.name.clone())
            }
            ExprKind::Call { callee, args } => self.call(callee, args, scope),
            ExprKind::Borrow { mode, target } if mode.name == "fork" => {
                ir::Expr::Fork(Box::new(self.name(&target.name, scope)))
            }
            ExprKind::Borrow { target, .. } => self.name(&target.name, scope),
            ExprKind::Bool(b) => ir::Expr::Bool(*b),
            ExprKind::Receive {
                message,
                about,
                timeout,
                on_timeout,
            } => {
                let seconds = match timeout.as_deref().map(|t| &t.kind) {
                    Some(ExprKind::Int { value, unit }) => {
                        let per = match unit.as_deref() {
                            Some("min") => 60,
                            Some("h") => 3600,
                            Some("days") => 86_400,
                            _ => 1,
                        };
                        value.saturating_mul(per)
                    }
                    _ => 0,
                };
                ir::Expr::Receive {
                    message: message.name.clone(),
                    about: about.as_ref().map(|a| Box::new(self.expr(a, scope))),
                    timeout_s: seconds,
                    on_timeout: Box::new(match on_timeout {
                        Some(v) => self.expr(v, scope),
                        None => ir::Expr::Text(String::new()),
                    }),
                }
            }
            ExprKind::Comprehension {
                body,
                var,
                over,
                cond,
            } => {
                let over = self.expr(over, scope);
                let slot = scope.bind(&var.name);
                let body = self.expr(body, scope);
                let cond = cond.as_ref().map(|c| Box::new(self.expr(c, scope)));
                scope.unbind(1);
                ir::Expr::Comprehension {
                    slot,
                    over: Box::new(over),
                    body: Box::new(body),
                    cond,
                }
            }
            ExprKind::Message(m) => {
                // The checker guarantees the entity and the handler exist.
                let (entity, handler, params) = match self.entities.get(m.entity.name.as_str()) {
                    Some((i, decl)) => {
                        let h = decl
                            .handlers
                            .iter()
                            .position(|h| h.name.name == m.handler.name)
                            .unwrap_or(0);
                        let params: Vec<String> = decl
                            .handlers
                            .get(h)
                            .map(|h| h.params.iter().map(|p| p.name.name.clone()).collect())
                            .unwrap_or_default();
                        (*i, h, params)
                    }
                    None => (0, 0, Vec::new()),
                };
                ir::Expr::Message {
                    send: m.send,
                    entity,
                    handler,
                    key: Box::new(self.expr(&m.key, scope)),
                    args: self.ordered(params.iter().map(String::as_str), &m.args, scope),
                }
            }
            ExprKind::Guarded { call, requires } => {
                let mut e = self.expr(call, scope);
                if let ir::Expr::Tool { requires: r, .. } = &mut e {
                    *r = requires.iter().map(|q| self.guard(q, scope)).collect();
                }
                e
            }
            // Only present in programs with errors, which are never lowered.
            ExprKind::Error => ir::Expr::Text(String::new()),
            ExprKind::Binary { op, left, right } => ir::Expr::Binary {
                op: op.clone(),
                left: Box::new(self.expr(left, scope)),
                right: Box::new(self.expr(right, scope)),
            },
            ExprKind::Unary { op, value } => ir::Expr::Unary {
                op: op.clone(),
                value: Box::new(self.expr(value, scope)),
            },
            ExprKind::If { cond, then, els } => ir::Expr::If {
                cond: Box::new(self.expr(cond, scope)),
                then: Box::new(self.expr(then, scope)),
                els: Box::new(self.expr(els, scope)),
            },
            ExprKind::Match { value, cases } => ir::Expr::Match {
                value: Box::new(self.expr(value, scope)),
                cases: cases
                    .iter()
                    .map(|c| {
                        // Names bind the variant's fields by position.
                        let fields = c
                            .variant
                            .as_ref()
                            .map(|v| self.variant_fields(&v.name))
                            .unwrap_or_default();
                        let binds: Vec<(String, usize)> = c
                            .binds
                            .iter()
                            .zip(fields)
                            .filter(|(b, _)| b.name != "_")
                            .map(|(b, f)| (f, scope.bind(&b.name)))
                            .collect();
                        let body = self.expr(&c.body, scope);
                        scope.unbind(binds.len());
                        ir::MatchCase {
                            variant: c.variant.as_ref().map(|v| v.name.clone()),
                            binds,
                            body,
                        }
                    })
                    .collect(),
            },
            ExprKind::Loop {
                var,
                init,
                max,
                body,
                on_limit,
                rounds,
            } => {
                let init = self.expr(init, scope);
                let slot = scope.bind(&var.name);
                let body = self.expr(body, scope);
                scope.unbind(1);
                ir::Expr::Loop {
                    slot,
                    init: Box::new(init),
                    max: *max,
                    body: Box::new(body),
                    on_limit: match on_limit {
                        OnLimit::Last => None,
                        OnLimit::Fail(lit) => Some(plain_text(lit)),
                        _ => Some(format!("the loop reached its limit of {max} turns")),
                    },
                    rounds: *rounds,
                }
            }
            // Steps become nested `let`s.
            ExprKind::Block { steps, tail } => {
                let mut bound = Vec::new();
                for (name, v) in steps {
                    let value = self.expr(v, scope);
                    bound.push((scope.bind(&name.name), value));
                }
                let mut e = self.expr(tail, scope);
                scope.unbind(bound.len());
                for (slot, value) in bound.into_iter().rev() {
                    e = ir::Expr::Let {
                        slot,
                        value: Box::new(value),
                        body: Box::new(e),
                    };
                }
                e
            }
            ExprKind::Each { var, over, body } => {
                let over = self.expr(over, scope);
                let slot = scope.bind(&var.name);
                let body = self.expr(body, scope);
                scope.unbind(1);
                ir::Expr::Each {
                    slot,
                    over: Box::new(over),
                    body: Box::new(body),
                }
            }
            ExprKind::Race(r) => {
                let branches = r
                    .branches
                    .iter()
                    .map(|(n, b)| (n.name.clone(), self.expr(b, scope)))
                    .collect();
                let (on_none, on_none_fail) = match &r.on_none {
                    Some(OnNone::Value(v)) => (Some(Box::new(self.expr(v, scope))), None),
                    Some(OnNone::Fail(lit)) => (None, Some(plain_text(lit))),
                    None => (None, Some("no branch of the race won".into())),
                };
                let slot = scope.bind("it");
                let cond = r.cond.as_ref().map(|c| Box::new(self.expr(c, scope)));
                scope.unbind(1);
                ir::Expr::Race {
                    count: r.count.map(|(n, _)| n),
                    branches,
                    slot,
                    cond,
                    on_none,
                    on_none_fail,
                }
            }
            ExprKind::Done(v) => ir::Expr::Done(Box::new(self.expr(v, scope))),
            ExprKind::Next(v) => ir::Expr::Next(Box::new(self.expr(v, scope))),
            ExprKind::Try(v) => ir::Expr::Try(Box::new(self.expr(v, scope))),
            ExprKind::Agent(a) => {
                let (prompt, args) = match a.task.as_ref().map(|t| &t.kind) {
                    Some(ExprKind::Call {
                        callee,
                        args: pargs,
                    }) => match &callee.kind {
                        ExprKind::Ident(p) => match self.prompts.get(p.as_str()) {
                            Some((i, params)) => (
                                *i,
                                self.ordered(params.iter().map(String::as_str), pargs, scope),
                            ),
                            None => (0, Vec::new()),
                        },
                        _ => (0, Vec::new()),
                    },
                    _ => (0, Vec::new()),
                };
                let action = |o: &OnLimit, what: &str| match o {
                    OnLimit::Fail(lit) => Some(plain_text(lit)),
                    OnLimit::FinalAnswer => None,
                    _ => Some(format!("the agent {what}")),
                };
                ir::Expr::Agent(Box::new(ir::Agent {
                    model: self.models.get(a.model.name.as_str()).copied().unwrap_or(0),
                    prompt,
                    args,
                    tools: a
                        .tools
                        .iter()
                        .filter_map(|t| self.tools.get(t.name.name.as_str()).map(|(i, _)| *i))
                        .collect(),
                    // Lent sandboxes fill the tool's borrowing parameters, in order.
                    bound: a
                        .tools
                        .iter()
                        .filter_map(|t| {
                            let (_, decl) = self.tools.get(t.name.name.as_str())?;
                            let slots = decl
                                .params
                                .iter()
                                .enumerate()
                                .filter(|(_, p)| p.borrow.is_some())
                                .map(|(i, _)| i);
                            Some(
                                slots
                                    .zip(t.lends.iter().map(|l| self.expr(l, scope)))
                                    .collect(),
                            )
                        })
                        .collect(),
                    max_turns: a.max_turns.map_or(1, |m| m.0),
                    on_turn_limit: action(&a.on_turn_limit, "reached its turn limit"),
                    on_stuck: action(&a.on_stuck, "got stuck repeating the same action"),
                    compact: a.compact.as_ref().and_then(|(p, at)| {
                        let (i, _) = self.prompts.get(p.name.as_str())?;
                        Some((*i, at.unwrap_or(COMPACT_AT)))
                    }),
                    skills: a
                        .skills
                        .iter()
                        .filter_map(|k| self.skills.get(k.name.as_str()).copied())
                        .collect(),
                }))
            }
        }
    }

    fn entity(&self, e: &EntityDecl) -> ir::Entity {
        let fields: Vec<String> = e.state.iter().map(|f| f.name.name.clone()).collect();
        let empty = Scope {
            params: Vec::new(),
            nodes: HashMap::new(),
            item: None,
            locals: RefCell::new(Vec::new()),
            slots: Cell::new(0),
            state: Vec::new(),
        };
        let state = e
            .state
            .iter()
            .map(|f| (f.name.name.clone(), self.expr(&f.init, &empty)))
            .collect();
        let handlers = e
            .handlers
            .iter()
            .map(|h| {
                let scope = Scope {
                    params: Vec::new(),
                    nodes: HashMap::new(),
                    item: None,
                    locals: RefCell::new(Vec::new()),
                    slots: Cell::new(0),
                    state: fields.clone(),
                };
                // Slot 0: the key; then the message's parameters.
                scope.bind(&e.key.name.name);
                for p in &h.params {
                    scope.bind(&p.name.name);
                }
                let answer = h.returns.as_ref().map(|r| self.expr(r, &scope));
                let updates = h
                    .updates
                    .iter()
                    .map(|(f, v)| (f.name.clone(), self.expr(v, &scope)))
                    .collect();
                ir::Handler {
                    name: h.name.name.clone(),
                    params: h.params.iter().map(|p| p.name.name.clone()).collect(),
                    answer,
                    updates,
                    nlocals: scope.slots.get(),
                }
            })
            .collect();
        ir::Entity {
            name: e.name.name.clone(),
            state,
            handlers,
        }
    }

    /// A `policy` (D36): the tool's parameters in slots `0..n`, as in a
    /// `def`.
    fn policy(&self, p: &PolicyDecl, t: &ToolDecl) -> ir::Policy {
        let scope = Scope {
            params: Vec::new(),
            nodes: HashMap::new(),
            item: None,
            locals: RefCell::new(Vec::new()),
            slots: Cell::new(0),
            state: Vec::new(),
        };
        for param in &t.params {
            scope.bind(&param.name.name);
        }
        let rules = p
            .rules
            .iter()
            .map(|r| ir::Rule {
                kind: match &r.kind {
                    RuleKind::Require(e) => ir::RuleKind::Require(self.expr(e, &scope)),
                    RuleKind::DenyInAgent(e) => {
                        ir::RuleKind::DenyInAgent(e.as_ref().map(|e| self.expr(e, &scope)))
                    }
                    RuleKind::From { param, tool, path } => ir::RuleKind::From {
                        param: t
                            .params
                            .iter()
                            .position(|x| x.name.name == param.name)
                            .unwrap_or(0),
                        tool: self.tools.get(tool.name.as_str()).map_or(0, |(i, _)| *i),
                        path: path.iter().map(|f| f.name.clone()).collect(),
                    },
                },
                text: r.text.clone(),
                message: r.message.as_ref().map(plain_text),
            })
            .collect();
        ir::Policy {
            rules,
            nlocals: scope.slots.get(),
        }
    }

    /// A `def`: parameters in slots `0..n`; its statements become one
    /// expression.
    fn def(&self, d: &DefDecl) -> ir::Def {
        let scope = Scope {
            params: Vec::new(),
            nodes: HashMap::new(),
            item: None,
            locals: RefCell::new(Vec::new()),
            slots: Cell::new(0),
            state: Vec::new(),
        };
        for p in &d.params {
            scope.bind(&p.name.name);
        }
        let body = self.block(&d.body, &scope, &|_| ir::Expr::Text(String::new()));
        ir::Def {
            name: d.name.name.clone(),
            params: d.params.iter().map(|p| p.name.name.clone()).collect(),
            nlocals: scope.slots.get(),
            body,
        }
    }

    /// Statements as one expression: `x = v` then the rest is `Let`; an
    /// `if` gives each name it assigns a new value, `If(cond, value at the
    /// end of the then-branch, value at the end of the other)`; `return`
    /// ends. `tail` is the value when the statements run out.
    fn block(
        &self,
        stmts: &[DefStmt],
        scope: &Scope,
        tail: &dyn Fn(&Scope) -> ir::Expr,
    ) -> ir::Expr {
        let Some((first, rest)) = stmts.split_first() else {
            return tail(scope);
        };
        match first {
            DefStmt::Return(e) => self.expr(e, scope),
            DefStmt::Assign(x, e) => {
                let value = self.expr(e, scope);
                let slot = scope.bind(&x.name);
                let body = self.block(rest, scope, tail);
                scope.unbind(1);
                ir::Expr::Let {
                    slot,
                    value: Box::new(value),
                    body: Box::new(body),
                }
            }
            DefStmt::If {
                cond, then, els, ..
            } => {
                let mut names = Vec::new();
                assigned(then, &mut names);
                assigned(els, &mut names);
                names.sort();
                names.dedup();
                // Every new value is built before any is bound: names in
                // them still mean the values from before the `if`.
                let c = self.expr(cond, scope);
                let values: Vec<ir::Expr> = names
                    .iter()
                    .map(|n| ir::Expr::If {
                        cond: Box::new(c.clone()),
                        then: Box::new(self.block(then, scope, &|s| self.name(n, s))),
                        els: Box::new(self.block(els, scope, &|s| self.name(n, s))),
                    })
                    .collect();
                let slots: Vec<usize> = names.iter().map(|n| scope.bind(n)).collect();
                let mut body = self.block(rest, scope, tail);
                scope.unbind(names.len());
                for (slot, value) in slots.into_iter().zip(values).rev() {
                    body = ir::Expr::Let {
                        slot,
                        value: Box::new(value),
                        body: Box::new(body),
                    };
                }
                body
            }
        }
    }

    /// The `on_uncertain` policy of a tool, if it has one.
    /// `compensate f(a, b)`: `f`, and `a` and `b` as parameters of `t`.
    fn compensate(&self, t: &ToolDecl) -> Option<(usize, Vec<usize>)> {
        let p = t.props.iter().find(|p| p.key.name == "compensate")?;
        let [
            Expr {
                kind: ExprKind::Call { callee, args },
                ..
            },
        ] = p.value.as_slice()
        else {
            return None;
        };
        let ExprKind::Ident(f) = &callee.kind else {
            return None;
        };
        let (tool, _) = self.tools.get(f.as_str())?;
        let args = args
            .iter()
            .filter_map(|a| match &a.value.kind {
                ExprKind::Ident(n) => t.params.iter().position(|p| p.name.name == *n),
                _ => None,
            })
            .collect();
        Some((*tool, args))
    }

    fn uncertain(&self, t: &ToolDecl) -> Option<ir::Uncertain> {
        let p = t.props.iter().find(|p| p.key.name == "on_uncertain")?;
        match p.value.as_slice() {
            [
                Expr {
                    kind: ExprKind::Ident(n),
                    ..
                },
            ] if n == "pause" => Some(ir::Uncertain::Pause),
            [
                Expr {
                    kind: ExprKind::Ident(n),
                    ..
                },
            ] if n == "accept_loss" => Some(ir::Uncertain::AcceptLoss),
            [
                Expr {
                    kind: ExprKind::Call { args, .. },
                    ..
                },
            ] => {
                // verify(f(a, b)): a and b are parameters of `t`.
                let Some(Arg {
                    value:
                        Expr {
                            kind:
                                ExprKind::Call {
                                    callee,
                                    args: inner,
                                },
                            ..
                        },
                    ..
                }) = args.first()
                else {
                    return None;
                };
                let ExprKind::Ident(f) = &callee.kind else {
                    return None;
                };
                let (tool, _) = self.tools.get(f.as_str())?;
                let args = inner
                    .iter()
                    .filter_map(|a| match &a.value.kind {
                        ExprKind::Ident(n) => t.params.iter().position(|p| p.name.name == *n),
                        _ => None,
                    })
                    .collect();
                Some(ir::Uncertain::Verify { tool: *tool, args })
            }
            _ => None,
        }
    }

    /// The fields of a variant, in order. `Ok` and `Failed` are the result
    /// of `try`.
    fn variant_fields(&self, name: &str) -> Vec<String> {
        match name {
            "Ok" => return vec!["value".into()],
            "Failed" => return vec!["error".into()],
            _ => {}
        }
        for decl in self.types.values() {
            if let TypeKind::Variants(vs) = &decl.ty.kind
                && let Some(v) = vs.iter().find(|v| v.name.name == name)
            {
                return v.fields.iter().map(|f| f.name.name.clone()).collect();
            }
        }
        Vec::new()
    }

    /// `Name(field=value)`: a record, or a variant with `kind`.
    fn construct(
        &self,
        kind: Option<&str>,
        fields: &[String],
        args: &[Arg],
        scope: &Scope,
    ) -> ir::Expr {
        let values = self.ordered(fields.iter().map(String::as_str), args, scope);
        let mut out: Vec<(String, ir::Expr)> = Vec::new();
        if let Some(k) = kind {
            out.push(("kind".into(), ir::Expr::Text(k.to_owned())));
        }
        out.extend(fields.iter().cloned().zip(values));
        ir::Expr::Record(out)
    }

    /// A precondition: `state.field` is the tool's state; everything else
    /// is a value of the graph, computed before the call.
    fn guard(&self, e: &Expr, scope: &Scope) -> ir::Expr {
        match &e.kind {
            ExprKind::Field { base, name } if matches!(&base.kind, ExprKind::Ident(s) if s == "state") => {
                ir::Expr::State(name.name.clone())
            }
            ExprKind::Binary { op, left, right } => ir::Expr::Binary {
                op: op.clone(),
                left: Box::new(self.guard(left, scope)),
                right: Box::new(self.guard(right, scope)),
            },
            ExprKind::Unary { op, value } => ir::Expr::Unary {
                op: op.clone(),
                value: Box::new(self.guard(value, scope)),
            },
            _ => self.expr(e, scope),
        }
    }

    fn name(&self, n: &str, scope: &Scope) -> ir::Expr {
        if let Some((_, slot)) = scope.locals.borrow().iter().rev().find(|(l, _)| l == n) {
            return ir::Expr::Local(*slot);
        }
        if scope.item == Some(n) {
            return ir::Expr::Item;
        }
        if let Some(i) = scope.params.iter().position(|p| *p == n) {
            return ir::Expr::Param(i);
        }
        if let Some(id) = scope.nodes.get(n) {
            return ir::Expr::Node(*id);
        }
        if scope.state.iter().any(|f| f == n) {
            return ir::Expr::State(n.to_owned());
        }
        match self.variants.get(n) {
            Some(true) => return ir::Expr::Text(n.to_owned()),
            Some(false) => {
                return ir::Expr::Record(vec![("kind".into(), ir::Expr::Text(n.to_owned()))]);
            }
            None => {}
        }
        ir::Expr::Text(String::new())
    }

    fn call(&self, callee: &Expr, args: &[Arg], scope: &Scope) -> ir::Expr {
        let ExprKind::Ident(name) = &callee.kind else {
            return ir::Expr::Text(String::new());
        };
        let model = self.models.get(name.as_str()).map(|&m| (m, false));
        let route = self.routers.get(name.as_str()).map(|&r| (r, true));
        if let Some((target, is_route)) = model.or(route) {
            // The checker guarantees one positional argument: a prompt call.
            let pc = args.iter().find(|a| a.name.is_none()).map(|a| &a.value);
            if let Some(Expr {
                kind:
                    ExprKind::Call {
                        callee: pcallee,
                        args: pargs,
                    },
                ..
            }) = pc
                && let ExprKind::Ident(pname) = &pcallee.kind
                && let Some((prompt, params)) = self.prompts.get(pname.as_str())
            {
                let args = self.ordered(params.iter().map(String::as_str), pargs, scope);
                return if is_route {
                    ir::Expr::Route {
                        router: target,
                        prompt: *prompt,
                        args,
                    }
                } else {
                    ir::Expr::Model {
                        model: target,
                        prompt: *prompt,
                        args,
                    }
                };
            }
            return ir::Expr::Text(String::new());
        }
        if let Some((def, decl)) = self.defs.get(name.as_str()) {
            let params = decl.params.iter().map(|p| p.name.name.as_str());
            return ir::Expr::Def {
                def: *def,
                args: self.ordered(params, args, scope),
            };
        }
        if let Some((tool, decl)) = self.tools.get(name.as_str()) {
            let params = decl.params.iter().map(|p| p.name.name.as_str());
            return ir::Expr::Tool {
                tool: *tool,
                args: self.ordered(params, args, scope),
                requires: Vec::new(),
            };
        }
        if let Some((graph, params)) = self.graphs.get(name.as_str()) {
            return ir::Expr::Graph {
                graph: *graph,
                args: self.ordered(params.iter().map(String::as_str), args, scope),
            };
        }
        if let Some(decl) = self.types.get(name.as_str())
            && let TypeKind::Record(fields) = &decl.ty.kind
        {
            let names: Vec<String> = fields.iter().map(|f| f.name.name.clone()).collect();
            return self.construct(None, &names, args, scope);
        }
        // Declared names win over built-in functions.
        if BUILTINS.contains(&name.as_str())
            && !self.types.contains_key(name.as_str())
            && !self.variants.contains_key(name.as_str())
        {
            return ir::Expr::Builtin {
                name: name.clone(),
                args: args.iter().map(|a| self.expr(&a.value, scope)).collect(),
            };
        }
        if self.variants.contains_key(name.as_str()) {
            for decl in self.types.values() {
                if let TypeKind::Variants(vs) = &decl.ty.kind
                    && let Some(v) = vs.iter().find(|v| v.name.name == *name)
                {
                    let names: Vec<String> = v.fields.iter().map(|f| f.name.name.clone()).collect();
                    return self.construct(Some(name), &names, args, scope);
                }
            }
        }
        ir::Expr::Text(String::new())
    }

    /// Arguments in parameter order: positional first, then by name.
    fn ordered<'a>(
        &self,
        params: impl Iterator<Item = &'a str>,
        args: &[Arg],
        scope: &Scope,
    ) -> Vec<ir::Expr> {
        let params: Vec<&str> = params.collect();
        let mut slots: Vec<Option<ir::Expr>> = vec![None; params.len()];
        let mut next = 0;
        for a in args {
            let slot = match &a.name {
                None => {
                    next += 1;
                    next - 1
                }
                Some(n) => match params.iter().position(|p| *p == n.name) {
                    Some(s) => s,
                    None => continue,
                },
            };
            if slot < slots.len() {
                slots[slot] = Some(self.expr(&a.value, scope));
            }
        }
        slots
            .into_iter()
            .map(|s| s.unwrap_or_else(|| ir::Expr::Text(String::new())))
            .collect()
    }

    /// A text literal: plain, or with `{...}` resolved in the graph's scope.
    fn text(&self, lit: &StrLit, scope: &Scope) -> ir::Expr {
        let parts = split_template(&lit.text);
        if parts.iter().all(|p| matches!(p, PromptPart::Lit(_))) {
            let text = parts
                .into_iter()
                .map(|p| match p {
                    PromptPart::Lit(s) => s,
                    PromptPart::Path(_) => String::new(),
                })
                .collect();
            return ir::Expr::Text(text);
        }
        // The k-th `{...}`: an expression when it is not a plain name.
        let mut k = 0;
        ir::Expr::Interp(
            parts
                .into_iter()
                .map(|p| match p {
                    PromptPart::Lit(s) => Part::Lit(s),
                    PromptPart::Path(path) => {
                        let e = lit.parts.get(k).and_then(Option::as_ref);
                        k += 1;
                        if let Some(e) = e.filter(|e| !is_path(e)) {
                            return Part::Expr(self.expr(e, scope));
                        }
                        let mut it = path.into_iter();
                        let root = it.next().unwrap_or_default();
                        let mut e = self.name(&root, scope);
                        for field in it {
                            e = ir::Expr::Field(Box::new(e), field);
                        }
                        Part::Expr(e)
                    }
                })
                .collect(),
        )
    }

    /// JSON Schema of a type, as accepted by OpenAI-compatible APIs.
    fn schema(&self, t: &TypeExpr, depth: usize) -> String {
        let TypeKind::Named { name, args, max } = &t.kind else {
            return "{\"type\":\"object\"}".into();
        };
        match (name.name.as_str(), args.as_slice()) {
            ("Text" | "Date" | "Duration", _) => "{\"type\":\"string\"}".into(),
            ("Nat", _) => "{\"type\":\"integer\",\"minimum\":0}".into(),
            ("Int", _) => "{\"type\":\"integer\"}".into(),
            ("Float" | "Money", _) => "{\"type\":\"number\"}".into(),
            ("Bool", _) => "{\"type\":\"boolean\"}".into(),
            ("List", [item]) => {
                let mut s = format!(
                    "{{\"type\":\"array\",\"items\":{}",
                    self.schema(item, depth + 1)
                );
                if let Some(m) = max {
                    s.push_str(&format!(",\"maxItems\":{m}"));
                }
                s.push('}');
                s
            }
            ("Map", [_, v]) => format!(
                "{{\"type\":\"object\",\"additionalProperties\":{}}}",
                self.schema(v, depth + 1)
            ),
            (user, _) => match self.types.get(user) {
                // Recursive types are cut off rather than expanded forever.
                Some(decl) if depth < 16 => self.user_schema(decl, depth),
                _ => "{\"type\":\"object\"}".into(),
            },
        }
    }

    fn user_schema(&self, decl: &TypeDecl, depth: usize) -> String {
        match &decl.ty.kind {
            TypeKind::Named { .. } => self.schema(&decl.ty, depth + 1),
            TypeKind::Record(fields) => {
                let props: Vec<String> = fields
                    .iter()
                    .map(|f| {
                        let mut name = String::new();
                        ir_string(&mut name, &f.name.name);
                        format!("{name}:{}", self.schema(&f.ty, depth + 1))
                    })
                    .collect();
                let required: Vec<String> = fields
                    .iter()
                    .map(|f| {
                        let mut name = String::new();
                        ir_string(&mut name, &f.name.name);
                        name
                    })
                    .collect();
                format!(
                    "{{\"type\":\"object\",\"properties\":{{{}}},\"required\":[{}]}}",
                    props.join(","),
                    required.join(",")
                )
            }
            TypeKind::Variants(vs) if vs.iter().all(|v| v.fields.is_empty()) => {
                let names: Vec<String> = vs
                    .iter()
                    .map(|v| {
                        let mut name = String::new();
                        ir_string(&mut name, &v.name.name);
                        name
                    })
                    .collect();
                format!("{{\"type\":\"string\",\"enum\":[{}]}}", names.join(","))
            }
            // One alternative per variant: `kind` names it, and its own
            // fields are required.
            TypeKind::Variants(vs) => {
                let alternatives: Vec<String> = vs
                    .iter()
                    .map(|v| {
                        let mut kind = String::new();
                        ir_string(&mut kind, &v.name.name);
                        let mut props = vec![format!(
                            "\"kind\":{{\"type\":\"string\",\"enum\":[{kind}]}}"
                        )];
                        let mut required = vec!["\"kind\"".to_owned()];
                        for f in &v.fields {
                            let mut name = String::new();
                            ir_string(&mut name, &f.name.name);
                            props.push(format!("{name}:{}", self.schema(&f.ty, depth + 1)));
                            required.push(name);
                        }
                        format!(
                            "{{\"type\":\"object\",\"properties\":{{{}}},\"required\":[{}]}}",
                            props.join(","),
                            required.join(",")
                        )
                    })
                    .collect();
                format!("{{\"anyOf\":[{}]}}", alternatives.join(","))
            }
        }
    }
}

fn ir_string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// `limits threads 8, rate 50/s, budget 2 USD` (already checked).
fn limits(entries: &[(Ident, Expr)]) -> ir::Limits {
    let mut l = ir::Limits::default();
    for (key, value) in entries {
        match (key.name.as_str(), &value.kind) {
            ("threads", ExprKind::Int { value, .. }) => l.threads = Some(*value),
            ("rate", ExprKind::Int { value, unit }) => {
                // `50/s`, `600/min`: stored per second, rounded up.
                let per = match unit.as_deref() {
                    Some("/min") => 60,
                    Some("/h") => 3600,
                    _ => 1,
                };
                l.rate_per_s = Some(value.div_ceil(per).max(1));
            }
            ("budget", ExprKind::Int { value, unit }) => {
                l.budget = Some((*value as f64, unit.clone().unwrap_or_default()));
            }
            ("budget", ExprKind::Float { value, unit }) => {
                l.budget = Some((*value, unit.clone().unwrap_or_default()));
            }
            _ => {}
        }
    }
    l
}

/// The text of a literal without interpolation.
fn plain_text(lit: &StrLit) -> String {
    split_template(&lit.text)
        .into_iter()
        .map(|p| match p {
            PromptPart::Lit(s) => s,
            PromptPart::Path(path) => format!("{{{}}}", path.join(".")),
        })
        .collect()
}

fn is_text(t: &TypeExpr) -> bool {
    matches!(&t.kind, TypeKind::Named { name, args, .. } if name.name == "Text" && args.is_empty())
}

fn tool(t: &ToolDecl) -> ir::Tool {
    let mut effect = Effect::Read;
    let mut max_output = None;
    let mut timeout_ms = None;
    let mut retry_on = Vec::new();
    for p in &t.props {
        match p.key.name.as_str() {
            "effect" => {
                let words: Vec<&str> = p
                    .value
                    .iter()
                    .filter_map(|e| match &e.kind {
                        ExprKind::Ident(n) => Some(n.as_str()),
                        _ => None,
                    })
                    .collect();
                effect = match words.as_slice() {
                    ["write", "once"] => Effect::WriteOnce,
                    ["write"] => Effect::Write,
                    ["sandbox"] => Effect::Sandbox,
                    _ => Effect::Read,
                };
            }
            "max_output" => {
                if let [
                    Expr {
                        kind: ExprKind::Int { value, .. },
                        ..
                    },
                ] = p.value.as_slice()
                {
                    max_output = Some(*value);
                }
            }
            "timeout" => {
                if let [
                    Expr {
                        kind: ExprKind::Int { value, unit },
                        ..
                    },
                ] = p.value.as_slice()
                {
                    let ms = match unit.as_deref() {
                        Some("ms") => 1,
                        Some("min") => 60_000,
                        Some("h") => 3_600_000,
                        _ => 1_000,
                    };
                    timeout_ms = Some(value.saturating_mul(ms));
                }
            }
            "retry_on" => {
                if let [
                    Expr {
                        kind: ExprKind::List(items),
                        ..
                    },
                ] = p.value.as_slice()
                {
                    retry_on = items
                        .iter()
                        .filter_map(|e| match &e.kind {
                            ExprKind::Ident(n) => Some(n.clone()),
                            _ => None,
                        })
                        .collect();
                }
            }
            _ => {}
        }
    }
    // Default timeouts per attempt (decision D22).
    let default = match effect {
        Effect::Read => 30_000,
        Effect::Sandbox => 600_000,
        Effect::Pure | Effect::Llm => 300_000,
        Effect::Write | Effect::WriteOnce => 60_000,
    };
    let description =
        t.props
            .iter()
            .find_map(|p| match (p.key.name.as_str(), p.value.as_slice()) {
                (
                    "description",
                    [
                        Expr {
                            kind: ExprKind::Str(lit),
                            ..
                        },
                    ],
                ) => Some(plain_text(lit)),
                _ => None,
            });
    let repeatable = t.props.iter().any(|p| p.key.name == "repeatable");
    let param = |n: &str| t.params.iter().position(|p| p.name.name == n);
    let single_name = |key: &str| {
        t.props
            .iter()
            .find_map(|p| match (p.key.name == key, p.value.as_slice()) {
                (
                    true,
                    [
                        Expr {
                            kind: ExprKind::Ident(n),
                            ..
                        },
                    ],
                ) => Some(n.clone()),
                _ => None,
            })
    };
    ir::Tool {
        idempotency_key: single_name("idempotency_key").and_then(|n| param(&n)),
        batch: single_name("batch").and_then(|n| param(&n)),
        on_uncertain: None,
        compensate: None,
        returns_unit: matches!(&t.ret.kind, TypeKind::Named { name, args, .. } if name.name == "Unit" && args.is_empty()),
        checks: single_name("checks"),
        borrows: t
            .params
            .iter()
            .map(|p| p.borrow.as_ref().map(|m| m.name == "edits"))
            .collect(),
        schema: String::new(),
        description,
        repeatable,
        name: t.name.name.clone(),
        params: t.params.iter().map(|p| p.name.name.clone()).collect(),
        effect,
        max_output,
        timeout_ms: timeout_ms.unwrap_or(default),
        retry_on,
        returns_text: is_text(&t.ret),
        returns: String::new(),
        policy: None,
    }
}

/// A prompt's text without the indentation of the source, split into
/// literal text and `{paths}`.
fn prompt_parts(lit: &StrLit) -> Vec<PromptPart> {
    split_template(&dedent(&lit.text))
}

/// Removes the common indentation and the blank first and last lines that
/// `"""` blocks have in the source.
pub(crate) fn dedent(text: &str) -> String {
    let mut lines: Vec<&str> = text.split('\n').collect();
    if lines.first().is_some_and(|l| l.trim().is_empty()) {
        lines.remove(0);
    }
    if lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    let indent = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start_matches(' ').len())
        .min()
        .unwrap_or(0);
    lines
        .iter()
        .map(|l| {
            if l.trim().is_empty() {
                ""
            } else {
                &l[indent.min(l.len())..]
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Splits raw literal text (escapes still in it) into text and `{paths}`.
pub(crate) fn split_template(raw: &str) -> Vec<PromptPart> {
    let mut parts = Vec::new();
    let mut lit = String::new();
    let mut i = 0;
    while i < raw.len() {
        let c = raw[i..].chars().next().unwrap_or('\0');
        match c {
            '\\' => {
                let next = raw[i + 1..].chars().next();
                match next {
                    Some('n') => lit.push('\n'),
                    Some('t') => lit.push('\t'),
                    Some('r') => lit.push('\r'),
                    Some(other) => lit.push(other),
                    None => {}
                }
                i += 1 + next.map_or(0, char::len_utf8);
            }
            '{' => {
                // To its `}`, quotes and nested braces inside it included;
                // a `{` that does not close on its line is just a brace.
                let Some(close) = calyx_syntax::interpolation_end(raw, i) else {
                    lit.push('{');
                    i += 1;
                    continue;
                };
                let inner = &raw[i + 1..close];
                if !lit.is_empty() {
                    parts.push(PromptPart::Lit(std::mem::take(&mut lit)));
                }
                parts.push(PromptPart::Path(
                    inner.split('.').map(|s| s.trim().to_owned()).collect(),
                ));
                i = close + 1;
            }
            c => {
                lit.push(c);
                i += c.len_utf8();
            }
        }
    }
    if !lit.is_empty() {
        parts.push(PromptPart::Lit(lit));
    }
    parts
}

/// A name, or fields of one: what `{...}` always took.
fn is_path(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Ident(_) => true,
        ExprKind::Field { base, .. } => is_path(base),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedents_prompt_blocks() {
        let text = "\n    Linha um.\n\n      recuo extra\n    Tema: {topic}\n    ";
        assert_eq!(dedent(text), "Linha um.\n\n  recuo extra\nTema: {topic}");
    }

    #[test]
    fn splits_templates() {
        let parts = split_template(r"a {x.y} b \{c\} \n");
        assert_eq!(
            parts,
            vec![
                PromptPart::Lit("a ".into()),
                PromptPart::Path(vec!["x".into(), "y".into()]),
                PromptPart::Lit(" b {c} \n".into()),
            ]
        );
    }
}
