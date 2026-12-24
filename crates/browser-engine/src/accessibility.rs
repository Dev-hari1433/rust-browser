//! Turns Servo's accessibility tree into the flat list a screen reader steps through.

use std::collections::HashMap;

use servo::accesskit::{Action, Affine, Node, NodeId, Rect, Role, Toggled, TreeId, TreeUpdate};

/// Enough for several screens; the rest follows when the user gets there.
const MAX_NODES: usize = 400;
const MAX_LABEL_CHARS: usize = 2_000;
const MAX_DEPTH: usize = 256;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccessibleRole {
    Text,
    Heading,
    Link,
    Button,
    CheckBox,
    RadioButton,
    TextField,
    ComboBox,
    Image,
}

/// One stop of the screen reader, in reading order.
#[derive(Clone, Debug, PartialEq)]
pub struct AccessibleNode {
    /// Stays the same for as long as the page shows the element.
    pub id: u32,
    pub role: AccessibleRole,
    pub label: String,
    pub value: Option<String>,
    /// Left, top, right and bottom in surface pixels.
    pub bounds: [i32; 4],
    pub clickable: bool,
    pub checked: Option<bool>,
    pub disabled: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AccessibilityAction {
    Click,
    Focus,
    ScrollForward,
    ScrollBackward,
    SetText(String),
}

type Key = (TreeId, NodeId);

/// The tree of one page, including the frames in it, each of which is a tree by itself.
#[derive(Default)]
pub(crate) struct AccessibilityTree {
    root: Option<TreeId>,
    roots: HashMap<TreeId, NodeId>,
    nodes: HashMap<Key, Node>,
    ids: HashMap<Key, u32>,
    keys: Vec<Key>,
    changed: bool,
}

struct Walk {
    found: Vec<AccessibleNode>,
    /// What can be seen or nearly so.
    area: Rect,
}

impl AccessibilityTree {
    /// `root` names the outermost tree.
    pub fn update(&mut self, root: Option<TreeId>, update: TreeUpdate) {
        self.changed = true;
        self.root = root;
        let tree = update.tree_id;
        if let Some(info) = update.tree
            && self.roots.insert(tree, info.root).is_some_and(|old| old != info.root)
        {
            self.nodes.retain(|(owner, _), _| *owner != tree);
        }
        for (id, node) in update.nodes {
            self.nodes.insert((tree, id), node);
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// The list for a surface of this size, if it changed since the last call.
    pub fn take_changes(&mut self, width: f64, height: f64) -> Option<Vec<AccessibleNode>> {
        if !std::mem::take(&mut self.changed) {
            return None;
        }
        self.drop_unreachable();
        let area = Rect::new(-1.0, -height, width + 1.0, height * 3.0);
        let mut walk = Walk { found: Vec::new(), area };
        if let Some(root) = self.root.and_then(|tree| Some((tree, *self.roots.get(&tree)?))) {
            let mut ids = std::mem::take(&mut self.ids);
            let mut keys = std::mem::take(&mut self.keys);
            self.visit(root, Affine::IDENTITY, 0, false, &mut walk, &mut |key| {
                *ids.entry(key).or_insert_with(|| {
                    keys.push(key);
                    keys.len() as u32
                })
            });
            (self.ids, self.keys) = (ids, keys);
        }
        Some(walk.found)
    }

    /// Updates mention new nodes but not removed ones.
    fn drop_unreachable(&mut self) {
        let Some(root) = self.root.and_then(|tree| Some((tree, *self.roots.get(&tree)?))) else {
            return;
        };
        let mut old = std::mem::take(&mut self.nodes);
        let mut open = vec![root];
        while let Some(key) = open.pop() {
            if let Some(node) = old.remove(&key) {
                open.extend(self.children(key.0, &node));
                self.nodes.insert(key, node);
            }
        }
    }

    fn children(&self, tree: TreeId, node: &Node) -> Vec<Key> {
        match node.tree_id() {
            Some(inner) => self.roots.get(&inner).map(|root| (inner, *root)).into_iter().collect(),
            None => node.children().iter().map(|child| (tree, *child)).collect(),
        }
    }

    /// `spoken` means that the text of the element around this one was reported, along
    /// with that of the inline elements in it.
    fn visit(
        &self,
        key: Key,
        outer: Affine,
        depth: usize,
        spoken: bool,
        walk: &mut Walk,
        id: &mut impl FnMut(Key) -> u32,
    ) {
        let Some(node) = self.nodes.get(&key) else { return };
        if node.is_hidden() || depth > MAX_DEPTH || walk.found.len() >= MAX_NODES {
            return;
        }
        let transform = node.transform().map_or(outer, |own| outer * *own);
        let bounds = node.bounds().map(|bounds| transform.transform_rect_bbox(bounds));
        let children = self.children(key.0, node);

        let role = role(node);
        // Text directly inside belongs to this element, unlike that of nested blocks.
        let has_text = children.iter().any(|child| {
            self.nodes
                .get(child)
                .is_some_and(|child| child.role() == Role::TextRun && !child.is_hidden())
        });
        let mut spoken = spoken && is_inline(node);
        let role = role.or((has_text && !spoken).then_some(AccessibleRole::Text));
        if let (Some(role), Some(bounds)) = (role, bounds)
            && !bounds.intersect(walk.area).is_empty()
        {
            let interactive = !matches!(
                role,
                AccessibleRole::Text | AccessibleRole::Heading | AccessibleRole::Image
            );
            let mut label = node.label().unwrap_or_default().trim().to_owned();
            if label.is_empty() && role != AccessibleRole::TextField {
                self.text(key, interactive, 0, &mut label);
            }
            let label: String = label
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(MAX_LABEL_CHARS)
                .collect();
            if !label.is_empty() || interactive {
                walk.found.push(AccessibleNode {
                    id: id(key),
                    role,
                    label,
                    value: node.value().map(str::to_owned),
                    bounds: [bounds.x0, bounds.y0, bounds.x1, bounds.y1]
                        .map(|edge| edge.round() as i32),
                    clickable: interactive || node.supports_action(Action::Click),
                    checked: node.toggled().map(|toggled| toggled == Toggled::True),
                    disabled: node.is_disabled(),
                });
            }
            if interactive {
                return;
            }
            spoken = true;
        }
        for child in children {
            self.visit(child, transform, depth + 1, spoken, walk, id);
        }
    }

    /// Collects the text of an element. Unless `all` is asked for, what the screen reader
    /// stops at separately is left out.
    fn text(&self, key: Key, all: bool, depth: usize, text: &mut String) {
        let Some(node) = self.nodes.get(&key) else { return };
        for child in self.children(key.0, node) {
            let Some(node) = self.nodes.get(&child).filter(|node| !node.is_hidden()) else {
                continue;
            };
            if node.role() == Role::TextRun {
                text.push_str(node.value().unwrap_or_default());
            } else if depth < MAX_DEPTH && text.len() < MAX_LABEL_CHARS * 4 {
                let inline = all || (role(node).is_none() && is_inline(node));
                if inline {
                    self.text(child, all, depth + 1, text);
                } else {
                    text.push(' ');
                }
            }
        }
    }
}

/// Elements that hold text of their own become stops of their own, except for those
/// that only format a few words.
fn is_inline(node: &Node) -> bool {
    const TAGS: [&str; 20] = [
        "abbr", "b", "bdi", "cite", "code", "del", "em", "font", "i", "ins", "kbd", "mark", "q",
        "s", "small", "span", "strong", "sub", "sup", "time",
    ];
    node.html_tag().is_some_and(|tag| tag == "u" || TAGS.contains(&tag))
}

fn role(node: &Node) -> Option<AccessibleRole> {
    Some(match node.role() {
        Role::Heading => AccessibleRole::Heading,
        Role::Link => AccessibleRole::Link,
        Role::Button
        | Role::DefaultButton
        | Role::Tab
        | Role::MenuItem
        | Role::DisclosureTriangle => AccessibleRole::Button,
        Role::CheckBox | Role::Switch => AccessibleRole::CheckBox,
        Role::RadioButton => AccessibleRole::RadioButton,
        Role::TextInput
        | Role::MultilineTextInput
        | Role::SearchInput
        | Role::EmailInput
        | Role::NumberInput
        | Role::PasswordInput
        | Role::PhoneNumberInput
        | Role::UrlInput => AccessibleRole::TextField,
        Role::ComboBox | Role::EditableComboBox | Role::ListBox => AccessibleRole::ComboBox,
        Role::Image => AccessibleRole::Image,
        _ => return html_role(node),
    })
}

/// Servo does not give form controls their roles yet, but does name the tag.
fn html_role(node: &Node) -> Option<AccessibleRole> {
    Some(match node.html_tag()? {
        "button" | "summary" => AccessibleRole::Button,
        "input" | "textarea" => AccessibleRole::TextField,
        "select" => AccessibleRole::ComboBox,
        "img" => AccessibleRole::Image,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use servo::accesskit::{Tree, Uuid};

    use super::*;

    fn node(role: Role, children: &[u64], bounds: Option<[f64; 4]>) -> Node {
        let mut node = Node::new(role);
        node.set_children(children.iter().map(|id| NodeId(*id)).collect::<Vec<_>>());
        if let Some([x0, y0, x1, y1]) = bounds {
            node.set_bounds(Rect::new(x0, y0, x1, y1));
        }
        node
    }

    fn text(value: &str) -> Node {
        let mut node = Node::new(Role::TextRun);
        node.set_value(value);
        node
    }

    #[test]
    fn a_page_becomes_a_list_of_stops_in_surface_pixels() {
        let (outer, inner) = (TreeId(Uuid::from_u128(1)), TreeId(Uuid::from_u128(2)));
        let mut tree = AccessibilityTree::default();
        let mut root = node(Role::ScrollView, &[1], None);
        root.set_transform(Affine::scale(2.0));
        let mut graft = node(Role::GenericContainer, &[], None);
        graft.set_tree_id(inner);
        let whole =
            |root| Some(Tree { root: NodeId(root), toolkit_name: None, toolkit_version: None });
        tree.update(
            Some(outer),
            TreeUpdate {
                nodes: vec![(NodeId(0), root), (NodeId(1), graft)],
                tree: whole(0),
                tree_id: outer,
                focus: NodeId(0),
            },
        );
        let mut scrolled = node(Role::Paragraph, &[3, 4, 6], Some([10.0, 20.0, 90.0, 40.0]));
        scrolled.set_transform(Affine::translate((0.0, -10.0)));
        let mut bold = node(Role::GenericContainer, &[7], Some([10.0, 20.0, 20.0, 30.0]));
        bold.set_html_tag("b");
        let page = vec![
            (NodeId(1), node(Role::RootWebArea, &[2, 8], Some([0.0, 0.0, 100.0, 9000.0]))),
            (NodeId(2), scrolled),
            (NodeId(3), text("Read ")),
            (NodeId(4), node(Role::Link, &[5], Some([50.0, 20.0, 60.0, 30.0]))),
            (NodeId(5), text("more")),
            (NodeId(6), bold),
            (NodeId(7), text("now")),
            (NodeId(8), node(Role::Heading, &[9], Some([0.0, 8000.0, 100.0, 8100.0]))),
            (NodeId(9), text("Far away")),
        ];
        tree.update(
            Some(outer),
            TreeUpdate { nodes: page, tree: whole(1), tree_id: inner, focus: NodeId(1) },
        );
        let found = tree.take_changes(200.0, 400.0).unwrap();
        let summary: Vec<_> = found
            .iter()
            .map(|node| (node.role, node.label.as_str(), node.bounds, node.clickable))
            .collect();
        assert_eq!(
            summary,
            [
                (AccessibleRole::Text, "Read now", [20, 20, 180, 60], false),
                (AccessibleRole::Link, "more", [100, 20, 120, 40], true),
            ]
        );
        assert!(tree.take_changes(200.0, 400.0).is_none());
    }
}
