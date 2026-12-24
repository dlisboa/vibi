//! The graph data type, its metrics and its JSON form.

use std::cmp::Reverse;
use std::collections::{BTreeMap, VecDeque};

use super::json::quote;

/// One node of a graph.
#[derive(Clone, Debug)]
pub struct Node {
    /// The short name, drawn next to the node.
    pub label: String,
    /// A second line: the file name, or the module.
    pub sub: String,
    /// The unique key of the group that holds the node.
    pub group: String,
    /// The name of the group, drawn on its bubble.
    pub group_label: String,
    /// An index into the list of top-level modules. It selects the color.
    pub color: usize,
    /// The text of the tooltip, first line.
    pub detail: String,
}

/// A directed edge: `from` uses `to`.
#[derive(Clone, Debug)]
pub struct Edge {
    /// The index of the user.
    pub from: usize,
    /// The index of the used node.
    pub to: usize,
    /// The number of uses.
    pub weight: u32,
    /// The uses by kind, such as `field` or `param`.
    pub kinds: BTreeMap<&'static str, u32>,
}

impl Edge {
    /// The uses by kind as a JSON object, such as `{"field":2}`.
    pub fn kinds_json(&self) -> String {
        let kinds: Vec<String> = self
            .kinds
            .iter()
            .map(|(kind, count)| format!("{}:{count}", quote(kind)))
            .collect();
        format!("{{{}}}", kinds.join(","))
    }
}

/// A graph with a title for its picture.
#[derive(Clone, Debug, Default)]
pub struct Graph {
    /// The title of the picture.
    pub title: String,
    /// One line that says what a node and an edge mean.
    pub subtitle: String,
    /// The nodes.
    pub nodes: Vec<Node>,
    /// The edges. Each pair `(from, to)` has at most one edge.
    pub edges: Vec<Edge>,
}

/// Numbers that tell how a node sits in the graph.
#[derive(Clone, Debug, Default)]
pub struct Metrics {
    /// The number of nodes that use this node directly.
    pub fan_in: Vec<usize>,
    /// The number of nodes that this node uses directly.
    pub fan_out: Vec<usize>,
    /// The number of nodes that use this node directly or through others.
    /// This is the blast radius of a change.
    pub blast: Vec<usize>,
    /// Harmonic closeness centrality, in 0 to 1. Edge direction is ignored.
    pub closeness: Vec<f64>,
}

impl Metrics {
    /// The `count` nodes where a change would spread the furthest, widest
    /// blast radius first. Equal nodes keep their order.
    pub fn widest(&self, count: usize) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.blast.len()).collect();
        order.sort_by_key(|&i| Reverse(self.blast[i]));
        order.truncate(count);
        order
    }
}

/// A builder that merges repeated uses into one edge per pair.
#[derive(Default)]
pub struct EdgeSet {
    pairs: BTreeMap<(usize, usize), BTreeMap<&'static str, u32>>,
}

impl EdgeSet {
    /// Count one use of kind `kind`. A use of a node by itself is dropped.
    pub fn add(&mut self, from: usize, to: usize, kind: &'static str) {
        if from != to {
            *self
                .pairs
                .entry((from, to))
                .or_default()
                .entry(kind)
                .or_default() += 1;
        }
    }

    /// The merged edges, sorted by `(from, to)`.
    pub fn finish(self) -> Vec<Edge> {
        self.pairs
            .into_iter()
            .map(|((from, to), kinds)| Edge {
                from,
                to,
                weight: kinds.values().sum(),
                kinds,
            })
            .collect()
    }
}

impl Graph {
    /// Remove the nodes that have no edge. Keep the order of the others.
    pub fn drop_isolated(&mut self) {
        let mut used = vec![false; self.nodes.len()];
        for edge in &self.edges {
            used[edge.from] = true;
            used[edge.to] = true;
        }
        let mut new_index = vec![usize::MAX; self.nodes.len()];
        let mut next = 0;
        for (i, keep) in used.iter().enumerate() {
            if *keep {
                new_index[i] = next;
                next += 1;
            }
        }
        let mut flags = used.iter();
        self.nodes.retain(|_| *flags.next().unwrap_or(&false));
        for edge in &mut self.edges {
            edge.from = new_index[edge.from];
            edge.to = new_index[edge.to];
        }
    }

    /// The group index of each node, and the first node of each group.
    /// Groups are numbered in the order of their first node.
    pub fn group_indices(&self) -> (Vec<usize>, Vec<usize>) {
        let mut by_key: BTreeMap<&str, usize> = BTreeMap::new();
        let mut first = Vec::new();
        let groups = self
            .nodes
            .iter()
            .enumerate()
            .map(|(i, node)| {
                *by_key.entry(node.group.as_str()).or_insert_with(|| {
                    first.push(i);
                    first.len() - 1
                })
            })
            .collect();
        (groups, first)
    }

    /// Compute the metrics of every node.
    #[allow(clippy::cast_precision_loss)]
    pub fn metrics(&self) -> Metrics {
        let n = self.nodes.len();
        let mut outgoing = vec![Vec::new(); n];
        let mut incoming = vec![Vec::new(); n];
        let mut both = vec![Vec::new(); n];
        for edge in &self.edges {
            outgoing[edge.from].push(edge.to);
            incoming[edge.to].push(edge.from);
            both[edge.from].push(edge.to);
            both[edge.to].push(edge.from);
        }
        for list in &mut both {
            list.sort_unstable();
            list.dedup();
        }
        let blast = (0..n)
            .map(|i| {
                distances(&incoming, i)
                    .iter()
                    .filter(|d| **d != u32::MAX)
                    .count()
                    - 1
            })
            .collect();
        let closeness = (0..n)
            .map(|i| {
                let sum: f64 = distances(&both, i)
                    .iter()
                    .filter(|d| **d != 0 && **d != u32::MAX)
                    .map(|d| 1.0 / f64::from(*d))
                    .sum();
                if n > 1 { sum / (n - 1) as f64 } else { 0.0 }
            })
            .collect();
        Metrics {
            fan_in: incoming.iter().map(Vec::len).collect(),
            fan_out: outgoing.iter().map(Vec::len).collect(),
            blast,
            closeness,
        }
    }

    /// The graph and its metrics as JSON, for later queries.
    pub fn to_json(&self, metrics: &Metrics) -> String {
        let nodes: Vec<String> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(i, node)| {
                format!(
                    "    {{\"id\":{i},\"label\":{},\"group\":{},\"detail\":{},\"fan_in\":{},\"fan_out\":{},\"blast\":{},\"closeness\":{:.5}}}",
                    quote(&node.label),
                    quote(&node.group),
                    quote(&node.detail),
                    metrics.fan_in[i],
                    metrics.fan_out[i],
                    metrics.blast[i],
                    metrics.closeness[i],
                )
            })
            .collect();
        let edges: Vec<String> = self
            .edges
            .iter()
            .map(|edge| {
                format!(
                    "    {{\"from\":{},\"to\":{},\"weight\":{},\"kinds\":{}}}",
                    edge.from,
                    edge.to,
                    edge.weight,
                    edge.kinds_json()
                )
            })
            .collect();
        format!(
            "{{\n  \"title\":{},\n  \"nodes\":[\n{}\n  ],\n  \"edges\":[\n{}\n  ]\n}}\n",
            quote(&self.title),
            nodes.join(",\n"),
            edges.join(",\n"),
        )
    }
}

/// Breadth-first distances from `start`. `u32::MAX` marks a node that the
/// search does not reach.
fn distances(adjacent: &[Vec<usize>], start: usize) -> Vec<u32> {
    let mut dist = vec![u32::MAX; adjacent.len()];
    let mut queue = VecDeque::from([start]);
    dist[start] = 0;
    while let Some(at) = queue.pop_front() {
        for &next in &adjacent[at] {
            if dist[next] == u32::MAX {
                dist[next] = dist[at] + 1;
                queue.push_back(next);
            }
        }
    }
    dist
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::json;

    fn node(label: &str) -> Node {
        Node {
            label: label.to_string(),
            sub: String::new(),
            group: "g".to_string(),
            group_label: "g".to_string(),
            color: 0,
            detail: label.to_string(),
        }
    }

    /// `a -> b -> c`, and an unused `d`.
    fn chain() -> Graph {
        let mut edges = EdgeSet::default();
        edges.add(0, 1, "use");
        edges.add(1, 2, "use");
        edges.add(1, 2, "call");
        edges.add(2, 2, "use");
        Graph {
            nodes: vec![node("a"), node("b"), node("c"), node("d")],
            edges: edges.finish(),
            ..Graph::default()
        }
    }

    #[test]
    fn edge_set_merges_pairs_and_drops_self_uses() {
        let graph = chain();
        assert_eq!(graph.edges.len(), 2);
        assert_eq!(graph.edges[1].weight, 2);
        assert_eq!(graph.edges[1].kinds["call"], 1);
    }

    #[test]
    fn metrics_follow_the_direction_of_use() {
        let metrics = chain().metrics();
        assert_eq!(metrics.fan_in, vec![0, 1, 1, 0]);
        assert_eq!(metrics.fan_out, vec![1, 1, 0, 0]);
        // A change in `c` reaches `b` and then `a`.
        assert_eq!(metrics.blast, vec![0, 1, 2, 0]);
        assert_eq!(metrics.widest(3), vec![2, 1, 0], "`a` is before `d`");
    }

    #[test]
    fn closeness_is_harmonic_and_ignores_direction() {
        let metrics = chain().metrics();
        // From `b`: a and c are at distance 1, d is not reached. (1 + 1) / 3.
        assert!((metrics.closeness[1] - 2.0 / 3.0).abs() < 1e-9);
        // From `a`: b at 1, c at 2. (1 + 0.5) / 3.
        assert!((metrics.closeness[0] - 0.5).abs() < 1e-9);
        assert!(metrics.closeness[3].abs() < 1e-9);
    }

    #[test]
    fn drop_isolated_renumbers_edges() {
        let mut graph = chain();
        graph.nodes.insert(0, node("lonely"));
        for edge in &mut graph.edges {
            edge.from += 1;
            edge.to += 1;
        }
        graph.drop_isolated();
        let labels: Vec<&str> = graph.nodes.iter().map(|n| n.label.as_str()).collect();
        assert_eq!(labels, vec!["a", "b", "c"]);
        assert_eq!((graph.edges[0].from, graph.edges[0].to), (0, 1));
    }

    #[test]
    fn json_is_valid_and_complete() {
        let graph = chain();
        let text = graph.to_json(&graph.metrics());
        let value = json::parse(&text).expect("valid json");
        let nodes = value
            .get("nodes")
            .and_then(json::Value::as_array)
            .expect("nodes");
        let edges = value
            .get("edges")
            .and_then(json::Value::as_array)
            .expect("edges");
        assert_eq!(nodes.len(), 4);
        assert_eq!(edges.len(), 2);
        let kinds = edges[1].get("kinds").and_then(|k| k.get("call"));
        assert_eq!(kinds.and_then(json::Value::as_u64), Some(1));
    }
}
