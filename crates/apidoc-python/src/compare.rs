//! A stub and its native module: what differs, and the docstrings the
//! stub lacks.

use std::collections::BTreeMap;

use lsdocs_apidoc::{Item, ItemKind, Param, ParamKind};

/// What stands for the parameters of a function when they are not known.
pub(crate) fn unknown() -> Param {
    Param {
        name: "...".to_owned(),
        ty: None,
        default: None,
        kind: ParamKind::Normal,
    }
}

/// What of the module `stub` is not so in `native`, each as a phrase.
pub(crate) fn differences(stub: &Item, native: &Item) -> Vec<String> {
    let mut out = Vec::new();
    let classes: BTreeMap<&str, &Item> = native
        .members
        .iter()
        .filter(|i| is_class(i))
        .map(|i| (i.name(), i))
        .collect();
    members(stub, native, "", &classes, &mut out);
    out
}

fn is_class(item: &Item) -> bool {
    matches!(item.kind, ItemKind::Class | ItemKind::Enum)
}

fn is_function(item: &Item) -> bool {
    matches!(item.kind, ItemKind::Function | ItemKind::Method)
}

fn members(
    stub: &Item,
    native: &Item,
    within: &str,
    classes: &BTreeMap<&str, &Item>,
    out: &mut Vec<String>,
) {
    for item in &stub.members {
        // Private names and special methods are not what a stub is for.
        if item.name().starts_with('_') {
            continue;
        }
        let name = format!("{within}{}", item.name());
        let Some(other) = native.members.iter().find(|m| m.name() == item.name()) else {
            // Data is often the stub's own: a type variable, an attribute
            // that only instances have.
            let is_said = is_class(item) || is_function(item) || item.kind == ItemKind::Property;
            if is_said && !is_inherited(native, item.name(), classes, 0) {
                out.push(format!("`{name}` is not in the module"));
            }
            continue;
        };
        if is_class(item) && is_function(other) {
            out.push(format!("`{name}` is a function, not a class"));
        } else if is_function(item) && is_class(other) {
            out.push(format!("`{name}` is a class, not a function"));
        } else {
            if let Some(difference) = parameters(item, other) {
                out.push(format!("`{name}` {difference}"));
            }
            if is_class(item) && is_class(other) {
                members(item, other, &format!("{name}."), classes, out);
            }
        }
    }
}

/// Whether the class `native` may have `name` from a base: one of the module
/// that has it, or one that is not known here.
fn is_inherited(native: &Item, name: &str, classes: &BTreeMap<&str, &Item>, depth: usize) -> bool {
    is_class(native)
        && depth < 32
        && native.bases.iter().any(|base| {
            let base = lsdocs_apidoc::marks::plain(base);
            let base = base.rsplit('.').next().unwrap_or_default().to_owned();
            classes.get(base.as_str()).is_none_or(|class| {
                class.members.iter().any(|m| m.name() == name)
                    || is_inherited(class, name, classes, depth + 1)
            })
        })
}

/// How the parameters of `native` are not those of `stub`, if both are known
/// and neither is overloaded.
fn parameters(stub: &Item, native: &Item) -> Option<String> {
    if !stub.overloads.is_empty() || !native.overloads.is_empty() {
        return None;
    }
    let of = |item: &Item| {
        let params = &item.signature.as_ref()?.params;
        let own: Vec<Param> = params
            .iter()
            .filter(|p| p.kind != ParamKind::Receiver)
            .cloned()
            .collect();
        // `*args, **kwargs` say nothing.
        let is_known = own.iter().all(|p| {
            !matches!(p.kind, ParamKind::Variadic | ParamKind::KeywordVariadic) && p.name != "..."
        });
        is_known.then_some(own)
    };
    let (ours, theirs) = (of(stub)?, of(native)?);
    let is_same = ours.len() == theirs.len()
        && ours.iter().zip(&theirs).all(|(one, other)| {
            let is_positional = one.kind == ParamKind::PositionalOnly
                || other.kind == ParamKind::PositionalOnly
                || one.name.starts_with("__");
            one.name == other.name || is_positional || is_placeholder(&other.name)
        });
    let shown = |params: &[Param]| {
        let names: Vec<&str> = params.iter().map(|p| p.name.as_str()).collect();
        format!("({})", names.join(", "))
    };
    (!is_same).then(|| format!("takes `{}`, not `{}`", shown(&theirs), shown(&ours)))
}

/// Whether `name` is one a binding framework gives a parameter without one:
/// `arg0`, or `arg`.
fn is_placeholder(name: &str) -> bool {
    name.strip_prefix("arg")
        .is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit()))
}

/// Gives `stub`, and what is in it, the docstrings of `native` where it has
/// none.
pub(crate) fn add_docs(stub: &mut Item, native: &Item) {
    let has_docs = stub.declarations().any(|one| one.docs.is_some());
    if !has_docs {
        if stub.overloads.len() == native.overloads.len() {
            for (one, other) in stub.overloads.iter_mut().zip(&native.overloads) {
                one.docs.clone_from(&other.docs);
            }
            stub.docs.clone_from(&native.docs);
        } else {
            let first = native.declarations().find_map(|one| one.docs.clone());
            stub.docs = native.docs.clone().or(first);
        }
    }
    for item in &mut stub.members {
        if let Some(other) = native.members.iter().find(|m| m.name() == item.name()) {
            add_docs(item, other);
        }
    }
}
