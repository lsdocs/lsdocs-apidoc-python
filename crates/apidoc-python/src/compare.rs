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
/// `others` are the names `native` has of other modules.
pub(crate) fn differences(stub: &Item, native: &Item, others: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let classes: BTreeMap<&str, &Item> = native
        .members
        .iter()
        .filter(|i| is_class(i))
        .map(|i| (i.name(), i))
        .collect();
    members(stub, native, "", &classes, &mut out);
    out.retain(|(name, _)| !others.contains(name));
    out.into_iter()
        .map(|(name, difference)| format!("`{name}` {difference}"))
        .collect()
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
    out: &mut Vec<(String, String)>,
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
                out.push((name, "is not in the module".to_owned()));
            }
            continue;
        };
        if is_class(item) && is_function(other) {
            out.push((name, "is a function, not a class".to_owned()));
        } else if is_function(item) && is_class(other) {
            out.push((name, "is a class, not a function".to_owned()));
        } else {
            if let Some(difference) = parameters(item, other) {
                out.push((name.clone(), difference));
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
        // Those given by name have no order.
        let mut own = own;
        own.sort_by_key(|p| match p.kind {
            ParamKind::KeywordOnly => (true, p.name.clone()),
            _ => (false, String::new()),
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
        stub.docs.clone_from(&native.docs);
        add_overload_docs(stub, native);
    }
    for item in &mut stub.members {
        if let Some(other) = native.members.iter().find(|m| m.name() == item.name()) {
            add_docs(item, other);
        }
    }
}

/// Gives each declaration of `stub` the docstring of the one of `native` with
/// its parameters, if there is but one. Their order says nothing.
fn add_overload_docs(stub: &mut Item, native: &Item) {
    let of = |item: &Item, with_types: bool| -> Vec<(String, Option<String>)> {
        let params = item.signature.iter().flat_map(|s| &s.params);
        params
            .filter(|p| p.kind != ParamKind::Receiver)
            .map(|p| {
                let ty = p.ty.as_deref().filter(|_| with_types);
                (p.name.clone(), ty.map(lsdocs_apidoc::marks::plain))
            })
            .collect()
    };
    let mut theirs: Vec<&Item> = native.overloads.iter().collect();
    if theirs.is_empty() {
        return;
    }
    let is_one = stub.overloads.is_empty();
    let mut ours: Vec<&mut Item> = match is_one {
        true => vec![stub],
        false => stub.overloads.iter_mut().collect(),
    };
    for with_types in [true, false] {
        let wanted: Vec<_> = ours.iter().map(|one| of(one, with_types)).collect();
        let mut taken = Vec::new();
        for (i, params) in wanted.iter().enumerate() {
            let is_same = |other: &&&Item| of(other, with_types) == *params;
            let mut same = theirs.iter().filter(is_same);
            let (Some(other), None) = (same.next(), same.next()) else {
                continue;
            };
            if wanted.iter().filter(|other| *other == params).count() == 1 {
                // The one there is says what is common to all too.
                if let Some(docs) = &other.docs
                    && (!is_one || ours[i].docs.is_none())
                {
                    ours[i].docs = Some(docs.clone());
                }
                taken.push((i, of(other, true)));
            }
        }
        theirs.retain(|other| !taken.iter().any(|(_, params)| *params == of(other, true)));
        for (i, _) in taken.iter().rev() {
            ours.remove(*i);
        }
    }
}
