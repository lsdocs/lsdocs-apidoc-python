//! The names annotations are made of, and what they stand for.

use std::collections::{BTreeMap, HashSet};

use lsdocs_apidoc::marks::{linked, mark, plain};
use lsdocs_apidoc::{Item, ItemKind, Signature};
use ruff_python_ast::{Expr, TypeParam, TypeParams};
use ruff_text_size::{Ranged, TextRange};

/// A name in an annotation.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Name {
    /// Its parts: `shapes.Circle`.
    parts: Vec<String>,
    /// The path of the class whose body it is written in.
    class: Option<Vec<String>>,
}

/// What names stand for where they are written.
#[derive(Debug, Default)]
struct Scope {
    /// The path of the class whose body it is, if it is one's.
    class: Option<Vec<String>>,
    /// Its type parameters.
    params: Vec<String>,
}

/// The names in the annotations of a module that stand for something
/// declared outside of them.
#[derive(Debug, Default)]
pub(crate) struct Names {
    all: Vec<Name>,
    known: BTreeMap<Name, usize>,
    scopes: Vec<Scope>,
}

impl Names {
    /// Enters what has the type parameters `params`: a class with its
    /// `class` path, once its body is read.
    pub fn enter(&mut self, params: Option<&TypeParams>, class: Option<&[String]>) {
        let params = params.into_iter().flat_map(|p| p.iter());
        self.scopes.push(Scope {
            class: class.map(<[String]>::to_vec),
            params: params.map(|p| p.name().as_str().to_owned()).collect(),
        });
    }

    pub fn leave(&mut self) {
        self.scopes.pop();
    }

    /// The text of the annotation `expr` in `source`, with the names in it
    /// marked.
    pub fn marked(&mut self, source: &str, expr: &Expr) -> String {
        self.marked_in(source, expr.range(), &[expr])
    }

    /// The text of the type parameter `param`, with the names in it marked.
    pub fn marked_param(&mut self, source: &str, param: &TypeParam) -> String {
        let (bound, default) = match param {
            TypeParam::TypeVar(p) => (p.bound.as_deref(), p.default.as_deref()),
            TypeParam::TypeVarTuple(p) => (None, p.default.as_deref()),
            TypeParam::ParamSpec(p) => (None, p.default.as_deref()),
        };
        let types: Vec<&Expr> = bound.into_iter().chain(default).collect();
        self.marked_in(source, param.range(), &types)
    }

    fn marked_in(&mut self, source: &str, range: TextRange, types: &[&Expr]) -> String {
        let mut places = Vec::new();
        for one in types {
            self.read(source, one, &mut places);
        }
        places.sort_by_key(|(place, _)| place.start());
        let mut out = String::new();
        let mut at = range.start();
        for (place, name) in places {
            if place.start() < at || place.end() > range.end() {
                continue;
            }
            out.push_str(&source[TextRange::new(at, place.start())]);
            out.push_str(&mark(name, &source[place]));
            at = place.end();
        }
        out.push_str(&source[TextRange::new(at, range.end())]);
        out
    }

    /// Adds where the names in the type `expr` are, and which each is, to
    /// `out`.
    fn read(&mut self, source: &str, expr: &Expr, out: &mut Vec<(TextRange, usize)>) {
        match expr {
            Expr::Name(_) | Expr::Attribute(_) => match parts(expr) {
                Some(parts) => out.extend(self.number(parts).map(|n| (expr.range(), n))),
                None => {
                    if let Expr::Attribute(a) = expr {
                        self.read(source, &a.value, out);
                    }
                }
            },
            Expr::Subscript(s) => {
                self.read(source, &s.value, out);
                let of = parts(&s.value).and_then(|p| p.last().cloned());
                match (of.as_deref(), &*s.slice) {
                    // Values, not types.
                    (Some("Literal"), _) => {}
                    // A type, and what is said of it.
                    (Some("Annotated"), Expr::Tuple(t)) => {
                        if let Some(first) = t.elts.first() {
                            self.read(source, first, out);
                        }
                    }
                    (_, slice) => self.read(source, slice, out),
                }
            }
            Expr::BinOp(b) => {
                self.read(source, &b.left, out);
                self.read(source, &b.right, out);
            }
            Expr::Tuple(t) => t.elts.iter().for_each(|e| self.read(source, e, out)),
            Expr::List(l) => l.elts.iter().for_each(|e| self.read(source, e, out)),
            Expr::Starred(s) => self.read(source, &s.value, out),
            Expr::Call(c) => self.read(source, &c.func, out),
            Expr::StringLiteral(s) => {
                let mut literals = s.value.iter();
                if let (Some(one), None) = (literals.next(), literals.next())
                    && let Ok(parsed) = ruff_python_parser::parse_string_annotation(source, one)
                {
                    self.read(source, parsed.expr(), out);
                }
            }
            _ => {}
        }
    }

    /// The number of the name `parts`; `None` for a type parameter.
    fn number(&mut self, parts: Vec<String>) -> Option<usize> {
        let first = parts.first()?;
        if self.scopes.iter().any(|s| s.params.contains(first)) {
            return None;
        }
        let name = Name {
            parts,
            class: self.scopes.iter().rev().find_map(|s| s.class.clone()),
        };
        let all = &mut self.all;
        Some(*self.known.entry(name).or_insert_with_key(|name| {
            all.push(name.clone());
            all.len() - 1
        }))
    }

    /// Makes the marked names in `module` and all it holds links of the
    /// signatures these have, and takes the marks off.
    pub fn link(&self, module: &mut Item) {
        let types: HashSet<&Vec<String>> = module
            .walk()
            .into_iter()
            .filter(|i| {
                matches!(
                    i.kind,
                    ItemKind::Class | ItemKind::Enum | ItemKind::TypeAlias
                )
            })
            .map(|i| &i.path)
            .collect();
        let targets: Vec<Vec<String>> = self
            .all
            .iter()
            .map(|name| {
                // Of the class it is in, a type: `date: date` is the
                // module's.
                if let (Some(class), Some(first)) = (&name.class, name.parts.first()) {
                    let own = [class, std::slice::from_ref(first)].concat();
                    if types.contains(&own) {
                        return [&own[..], &name.parts[1..]].concat();
                    }
                }
                [&module.path[..], &name.parts].concat()
            })
            .collect();
        for member in &mut module.members {
            settle(member, &targets);
        }
    }
}

/// The parts of a dotted name.
fn parts(expr: &Expr) -> Option<Vec<String>> {
    match expr {
        Expr::Name(n) => Some(vec![n.id.as_str().to_owned()]),
        Expr::Attribute(a) => {
            let mut out = parts(&a.value)?;
            out.push(a.attr.as_str().to_owned());
            Some(out)
        }
        _ => None,
    }
}

fn settle(item: &mut Item, targets: &[Vec<String>]) {
    let (_, links) = linked(&crate::signature(item), |id| {
        let target = targets.get(id.parse::<usize>().ok()?)?;
        Some((target.clone(), "obj".to_owned()))
    });
    let clean = |text: &mut String| *text = plain(text);
    item.ty.iter_mut().for_each(clean);
    item.value.iter_mut().for_each(clean);
    item.bases.iter_mut().for_each(clean);
    if let Some(signature) = &mut item.signature {
        signature.generics.iter_mut().for_each(clean);
        signature.returns.iter_mut().for_each(clean);
        for param in &mut signature.params {
            param.ty.iter_mut().for_each(clean);
        }
    }
    // An implementation has no signature: its overloads have.
    if !links.is_empty() && (item.signature.is_some() || item.overloads.is_empty()) {
        item.signature.get_or_insert_with(Signature::default).links = links;
    }
    for one in item.overloads.iter_mut().chain(&mut item.members) {
        settle(one, targets);
    }
}
