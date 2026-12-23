//! The GTK side of the rows: one list store per level, changed in place so that the list keeps
//! its widgets, and what is open survives.

use super::model::{Node, NodeData, NodeId};
use gtk::{gio, glib, prelude::*};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
};

/// One row's object in the list stores.
struct Item {
    id: NodeId,
    data: RefCell<NodeData>,
    /// The rows under it; only an expandable row has a store.
    children: Option<gio::ListStore>,
}

pub(super) struct Store {
    roots: gio::ListStore,
    /// The visible rows: the roots and what is open under them.
    pub(super) rows: gtk::TreeListModel,
}

impl Store {
    pub(super) fn new() -> Self {
        let roots = gio::ListStore::new::<glib::BoxedAnyObject>();
        let rows = gtk::TreeListModel::new(roots.clone(), false, false, |object| {
            object
                .downcast_ref::<glib::BoxedAnyObject>()?
                .borrow::<Item>()
                .children
                .clone()
                .map(Cast::upcast)
        });
        Self { roots, rows }
    }

    /// Makes the stores hold `nodes`, touching only what differs.
    pub(super) fn reconcile(&self, nodes: &[Node]) {
        reconcile(&self.roots, nodes);
    }

    /// The rows that are open, among those that show.
    pub(super) fn open(&self) -> HashSet<NodeId> {
        (0..self.rows.n_items())
            .filter_map(|position| self.rows.row(position))
            .filter(gtk::TreeListRow::is_expanded)
            .filter_map(|row| id_of(&row))
            .collect()
    }

    /// Opens every row in `open`, including those that show only once their parent is open.
    pub(super) fn open_rows(&self, open: &HashSet<NodeId>) {
        let mut position = 0;
        while position < self.rows.n_items() {
            if let Some(row) = self.rows.row(position) {
                if !row.is_expanded() && id_of(&row).is_some_and(|id| open.contains(&id)) {
                    row.set_expanded(true);
                }
            }
            position += 1;
        }
    }

    pub(super) fn position_of(&self, id: &NodeId) -> Option<u32> {
        (0..self.rows.n_items()).find(|&position| {
            self.rows.row(position).and_then(|row| id_of(&row)).as_ref() == Some(id)
        })
    }
}

fn object_of(row: &gtk::TreeListRow) -> Option<glib::BoxedAnyObject> {
    row.item().and_downcast()
}

pub(super) fn id_of(row: &gtk::TreeListRow) -> Option<NodeId> {
    object_of(row).map(|object| object.borrow::<Item>().id.clone())
}

/// A copy of what the row shows, so no borrow outlives the call.
pub(super) fn data_of(row: &gtk::TreeListRow) -> Option<NodeData> {
    object_of(row).map(|object| object.borrow::<Item>().data.borrow().clone())
}

fn item_at(store: &gio::ListStore, position: u32) -> Option<glib::BoxedAnyObject> {
    store.item(position).and_downcast()
}

fn new_object(node: &Node) -> glib::BoxedAnyObject {
    let children = node.expandable().then(|| {
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        reconcile(&store, &node.children);
        store
    });
    glib::BoxedAnyObject::new(Item {
        id: node.id.clone(),
        data: RefCell::new(node.data.clone()),
        children,
    })
}

// The recursion is as deep as the tree, which `Organization::tree` bounds.
fn reconcile(store: &gio::ListStore, nodes: &[Node]) {
    let wanted: HashMap<&NodeId, bool> = nodes
        .iter()
        .map(|node| (&node.id, node.expandable()))
        .collect();
    // Gone rows go, and so do rows that gained or lost their arrow: the tree model asks once
    // whether a row can be opened, so such a row needs a new object.
    for position in (0..store.n_items()).rev() {
        let keep = item_at(store, position).is_some_and(|object| {
            let item = object.borrow::<Item>();
            wanted.get(&item.id) == Some(&item.children.is_some())
        });
        if !keep {
            store.remove(position);
        }
    }
    for (position, node) in (0..).zip(nodes) {
        let found = (position..store.n_items()).find(|&at| {
            item_at(store, at).is_some_and(|object| object.borrow::<Item>().id == node.id)
        });
        let Some((at, object)) = found.and_then(|at| Some((at, item_at(store, at)?))) else {
            store.insert(position, &new_object(node));
            continue;
        };
        if at != position {
            store.remove(at);
            store.insert(position, &object);
        }
        let item = object.borrow::<Item>();
        if *item.data.borrow() != node.data {
            item.data.replace(node.data.clone());
        }
        if let Some(children) = &item.children {
            reconcile(children, &node.children);
        }
    }
}
