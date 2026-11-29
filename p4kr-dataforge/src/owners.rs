//! Stable addresses for weak pointers (`--stable-pointers`).
//!
//! The reference writes a weak pointer as `Type[XXXX]`, `XXXX` being the instance's index in its
//! struct's pool: any instance added earlier in the pool shifts it, so every patch rewrites lines
//! whose record did not change. Here the pointer names where its target is written instead: the
//! GUID of the record that owns it and the element path inside that record,
//! `Type[<guid>/parts/Part[2]]` (`Type[<guid>]` for the record itself).
//!
//! An instance is owned where it is reached through an owning edge: a record, a strong pointer,
//! a strong or class array element (a weak array element only reaches it). The first owner wins,
//! records in order then document order. A target owned nowhere keeps the pool index.

use crate::record;
use crate::value::guid_text;
use crate::{Db, Instance};
use p4kr_xmlwrite::names::element_name;
use p4kr_xmlwrite::{Child, Doc};
use std::collections::{HashMap, HashSet};

/// Owner address of each weak pointer target, `<guid>` or `<guid>/<path>`.
#[derive(Debug, Default)]
pub struct Owners {
    addresses: HashMap<Instance, String>,
}

impl Owners {
    /// Both passes over every record, one at a time. Callers with threads use
    /// `Db::weak_targets`, `Db::owned_targets` and `Owners::collect` instead.
    pub fn build(db: &Db<'_>) -> Owners {
        let records = 0..db.record_count() as u32;
        let wanted: HashSet<Instance> = records.clone().flat_map(|r| db.weak_targets(r)).collect();
        Owners::collect(records.map(|r| db.owned_targets(r, &wanted)))
    }

    /// Merges `Db::owned_targets` of each record, given in record order: the first owner wins.
    pub fn collect(per_record: impl IntoIterator<Item = Vec<(Instance, String)>>) -> Owners {
        let mut addresses = HashMap::new();
        for (instance, address) in per_record.into_iter().flatten() {
            addresses.entry(instance).or_insert(address);
        }
        Owners { addresses }
    }

    pub fn address(&self, instance: Instance) -> Option<&str> {
        self.addresses.get(&instance).map(String::as_str)
    }

    /// Number of targets with an owner.
    pub fn len(&self) -> usize {
        self.addresses.len()
    }

    pub fn is_empty(&self) -> bool {
        self.addresses.is_empty()
    }
}

impl Db<'_> {
    /// Instances a weak pointer field of `record` points at (pass 1). A record beyond the size or
    /// work bounds gives none.
    pub fn weak_targets(&self, record: u32) -> Vec<Instance> {
        record::traced_doc(self, record).map_or_else(|_| Vec::new(), |(_, trace)| trace.weak)
    }

    /// Instances of `wanted` owned in `record`, with their address (pass 2), in document order.
    pub fn owned_targets(
        &self,
        record: u32,
        wanted: &HashSet<Instance>,
    ) -> Vec<(Instance, String)> {
        let Some(guid) = self.record_def(record).map(|r| guid_text(&r.guid)) else {
            return Vec::new();
        };
        let Ok((Some(doc), trace)) = record::traced_doc(self, record) else {
            return Vec::new();
        };
        let paths = ElementPaths::new(&doc);
        trace
            .owned
            .iter()
            .filter(|(_, instance)| wanted.contains(instance))
            .filter_map(|&(el, instance)| {
                let path = paths.of(el)?;
                let address = if path.is_empty() {
                    guid.clone()
                } else {
                    format!("{guid}/{path}")
                };
                Some((instance, address))
            })
            .collect()
    }
}

/// Path of each element reachable from the root: element names as written, joined by `/`, with
/// the 1-based rank among same-name siblings when there are several (XPath style).
struct ElementPaths {
    parent: Vec<Option<usize>>,
    step: Vec<String>,
    root: Option<usize>,
}

impl ElementPaths {
    fn new(doc: &Doc<'_>) -> ElementPaths {
        let n = doc.elements.len();
        let mut parent = vec![None; n];
        let mut step = vec![String::new(); n];
        let mut todo: Vec<usize> = doc.root.into_iter().collect();
        while let Some(p) = todo.pop() {
            let kids: Vec<usize> = doc.elements[p]
                .children
                .iter()
                .filter_map(|c| match c {
                    Child::Element(k) if *k < n && parent[*k].is_none() && Some(*k) != doc.root => {
                        Some(*k)
                    }
                    _ => None,
                })
                .collect();
            let name = |k: usize| element_name(&doc.elements[k].name);
            let mut totals: HashMap<&str, u32> = HashMap::new();
            for &k in &kids {
                *totals.entry(name(k)).or_default() += 1;
            }
            let mut ranks: HashMap<&str, u32> = HashMap::new();
            for &k in &kids {
                let rank = ranks.entry(name(k)).or_default();
                *rank += 1;
                step[k] = if totals[name(k)] > 1 {
                    format!("{}[{rank}]", name(k))
                } else {
                    name(k).to_owned()
                };
                parent[k] = Some(p);
                todo.push(k);
            }
        }
        ElementPaths {
            parent,
            step,
            root: doc.root,
        }
    }

    /// `""` for the root, `None` for an element the root does not reach.
    fn of(&self, el: usize) -> Option<String> {
        let mut steps = Vec::new();
        let mut cur = el;
        while Some(cur) != self.root {
            steps.push(self.step[cur].as_str());
            cur = (*self.parent.get(cur)?)?;
        }
        steps.reverse();
        Some(steps.join("/"))
    }
}
