//! The scanned file tree: a flat arena where every node's children are
//! contiguous and sorted largest-first.

use std::cmp::Reverse;
use std::collections::VecDeque;

pub const ROOT: u32 = 0;

pub struct Node {
    pub name: Box<str>,
    pub size: u64,
    /// Files beneath this node (1 for a file).
    pub items: u64,
    pub parent: u32,
    pub first_child: u32,
    pub child_count: u32,
    pub is_dir: bool,
}

pub struct Tree {
    nodes: Vec<Node>,
}

/// A node handed to [`Tree::build`]. `dir` carries whatever the scanner needs
/// to expand the node's own children later; `None` means it is a file.
pub struct Child<S> {
    pub name: Box<str>,
    pub size: u64,
    pub items: u64,
    pub dir: Option<S>,
}

impl Tree {
    /// Build the arena breadth-first. `expand` is called once per directory and
    /// pushes that directory's children in any order.
    pub fn build<S>(root: Child<S>, mut expand: impl FnMut(S, &mut Vec<Child<S>>)) -> Tree {
        let mut nodes = vec![Node {
            name: root.name,
            size: root.size,
            items: root.items,
            parent: ROOT,
            first_child: 0,
            child_count: 0,
            is_dir: true,
        }];
        let mut queue = VecDeque::new();
        if let Some(src) = root.dir {
            queue.push_back((ROOT, src));
        }

        let mut kids = Vec::new();
        while let Some((parent, src)) = queue.pop_front() {
            expand(src, &mut kids);
            kids.sort_unstable_by_key(|c| Reverse(c.size));
            nodes[parent as usize].first_child = nodes.len() as u32;
            nodes[parent as usize].child_count = kids.len() as u32;
            for child in kids.drain(..) {
                let ix = nodes.len() as u32;
                nodes.push(Node {
                    name: child.name,
                    size: child.size,
                    items: child.items,
                    parent,
                    first_child: 0,
                    child_count: 0,
                    is_dir: child.dir.is_some(),
                });
                if let Some(src) = child.dir {
                    queue.push_back((ix, src));
                }
            }
        }
        Tree { nodes }
    }

    pub fn node(&self, ix: u32) -> &Node {
        &self.nodes[ix as usize]
    }

    pub fn root(&self) -> &Node {
        self.node(ROOT)
    }

    pub fn children(&self, ix: u32) -> &[Node] {
        let n = self.node(ix);
        &self.nodes[n.first_child as usize..(n.first_child + n.child_count) as usize]
    }

    /// Node indices from the root down to `ix`, inclusive.
    pub fn ancestry(&self, mut ix: u32) -> Vec<u32> {
        let mut out = vec![ix];
        while ix != ROOT {
            ix = self.node(ix).parent;
            out.push(ix);
        }
        out.reverse();
        out
    }

    pub fn full_path(&self, ix: u32) -> String {
        let parts: Vec<&str> = self.ancestry(ix).iter().map(|&a| &*self.node(a).name).collect();
        // A drive root's name already ends with a separator ("C:\"); a scanned folder's doesn't.
        if parts[0].ends_with('\\') || parts.len() == 1 {
            format!("{}{}", parts[0], parts[1..].join("\\"))
        } else {
            parts.join("\\")
        }
    }
}
