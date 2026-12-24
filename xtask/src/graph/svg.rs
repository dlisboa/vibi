//! Draw a placed graph as an SVG picture.
//!
//! The picture follows the color scheme of the viewer. A node is a circle:
//! its size is the number of nodes that use it, so the widest circles are the
//! places where a change spreads. A group is a faint bubble. In a browser, the
//! mouse over a node shows its edges and its neighbors, and dims the rest.

use std::fmt::Write;

use super::layout::{self, Placed, Point};
use super::model::{Edge, Graph, Metrics, Node};

/// The space around the picture.
const MARGIN: f64 = 56.0;
/// The height of the title area.
const HEADER: f64 = 128.0;

/// How to draw one graph.
pub struct Style {
    /// The radius of a node that nothing uses.
    pub base: f64,
    /// The growth of the radius with the square root of the fan-in.
    pub scale: f64,
    /// The largest radius.
    pub cap: f64,
    /// The font size of the node labels.
    pub font: f64,
    /// True to write a second line, the file name, under a label.
    pub show_sub: bool,
    /// Only nodes with at least this fan-in get a label.
    pub label_min_fan_in: usize,
    /// Lines of help text under the title.
    pub notes: Vec<String>,
}

impl Style {
    /// True if a node that `fan_in` nodes use gets a label.
    pub fn shows_label(&self, fan_in: usize) -> bool {
        fan_in >= self.label_min_fan_in
    }
}

/// One graph, laid out and measured.
pub struct Drawn {
    /// `modules`, `types` or `functions`.
    pub key: &'static str,
    /// The graph.
    pub graph: Graph,
    /// The metrics of the graph.
    pub metrics: Metrics,
    /// The positions and bubbles.
    pub placed: Placed,
    /// The radius of each node.
    pub visual: Vec<f64>,
    /// How the graph is drawn.
    pub style: Style,
}

impl Drawn {
    /// Give each node of `graph` its size and its place.
    pub fn new(key: &'static str, graph: Graph, metrics: Metrics, style: Style) -> Drawn {
        let (visual, space) = radii(&graph, &metrics, &style);
        let (groups, _) = graph.group_indices();
        let edges: Vec<(usize, usize, f64)> = graph
            .edges
            .iter()
            .map(|e| (e.from, e.to, f64::from(e.weight)))
            .collect();
        let placed = layout::place(&groups, &space, &edges);
        Drawn {
            key,
            graph,
            metrics,
            placed,
            visual,
            style,
        }
    }

    /// The width and height of the picture, with the title and the margins.
    fn size(&self) -> (f64, f64) {
        let (width, height) = self.placed.size;
        (
            (width + 2.0 * MARGIN).max(960.0),
            height + 2.0 * MARGIN + HEADER,
        )
    }

    /// The place in the picture of a point of the layout.
    fn at(&self, p: Point) -> Point {
        let left = (self.size().0 - self.placed.size.0) / 2.0;
        (p.0 + left, p.1 + (MARGIN + HEADER))
    }
}

/// The radius of each node, and the space that each node needs in the layout.
/// The space includes the label.
fn radii(graph: &Graph, metrics: &Metrics, style: &Style) -> (Vec<f64>, Vec<f64>) {
    let mut visual = Vec::new();
    let mut space = Vec::new();
    for (i, node) in graph.nodes.iter().enumerate() {
        #[allow(clippy::cast_precision_loss)]
        let r = (style.base + style.scale * (metrics.fan_in[i] as f64).sqrt()).min(style.cap);
        visual.push(r);
        #[allow(clippy::cast_precision_loss)]
        let half_label = if style.shows_label(metrics.fan_in[i]) {
            let sub = if style.show_sub { &node.sub } else { "" };
            let chars = node.label.chars().count().max(sub.chars().count());
            (chars as f64 * style.font * 0.3).min(30.0)
        } else {
            0.0
        };
        space.push((r + 3.0).max(half_label));
    }
    (visual, space)
}

/// Draw the graph as SVG.
pub fn render(d: &Drawn) -> String {
    let (width, height) = d.size();
    let nodes = &d.graph.nodes;
    let colors = nodes.iter().map(|n| n.color).max().map_or(1, |m| m + 1);
    let mut out = String::new();
    let _ = writeln!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width:.0} {height:.0}\" width=\"{width:.0}\" height=\"{height:.0}\">"
    );
    let _ = writeln!(out, "<title>{}</title>", escape(&d.graph.title));
    out.push_str(&styles(colors));
    out.push_str(&markers(colors));
    let _ = writeln!(
        out,
        "<rect class=\"bg\" width=\"{width:.0}\" height=\"{height:.0}\"/>"
    );
    out.push_str(&header(d));
    out.push_str(&bubbles(d));
    let mut edges: Vec<&Edge> = d.graph.edges.iter().collect();
    edges.sort_by_key(|e| e.weight);
    out.push_str("<g class=\"edges\">\n");
    for edge in edges {
        out.push_str(&edge_path(d, edge));
    }
    out.push_str("</g>\n<g class=\"nodes\">\n");
    for i in 0..nodes.len() {
        out.push_str(&node_circle(d, i));
    }
    out.push_str("</g>\n");
    out.push_str(SCRIPT);
    out.push_str("</svg>\n");
    out
}

/// Node `i` with its tooltip, and its label if it has one.
fn node_circle(d: &Drawn, i: usize) -> String {
    let node = &d.graph.nodes[i];
    let metrics = &d.metrics;
    let (x, y) = d.at(d.placed.pos[i]);
    let radius = d.visual[i];
    let tooltip = format!(
        "{}\nused by {} \u{b7} uses {} \u{b7} blast radius {} \u{b7} closeness {:.2}",
        node.detail, metrics.fan_in[i], metrics.fan_out[i], metrics.blast[i], metrics.closeness[i]
    );
    let mut out = format!("<g class=\"n c{}\" data-i=\"{i}\">\n", node.color);
    let _ = writeln!(out, "<title>{}</title>", escape(&tooltip));
    let _ = writeln!(
        out,
        "<circle cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"{radius:.1}\"/>"
    );
    if d.style.shows_label(metrics.fan_in[i]) {
        out.push_str(&label(node, (x, y + radius), &d.style));
    }
    out.push_str("</g>\n");
    out
}

/// The name of a node, under the point `below`.
fn label(node: &Node, below: Point, style: &Style) -> String {
    let mut out = format!(
        "<text class=\"l\" x=\"{:.1}\" y=\"{:.1}\" font-size=\"{}\">{}</text>\n",
        below.0,
        below.1 + style.font + 2.0,
        style.font,
        escape(&node.label)
    );
    if style.show_sub {
        let _ = writeln!(
            out,
            "<text class=\"s\" x=\"{:.1}\" y=\"{:.1}\" font-size=\"{}\">{}</text>",
            below.0,
            below.1 + style.font * 2.0 + 3.0,
            style.font - 2.0,
            escape(&node.sub)
        );
    }
    out
}

/// The style sheet: theme colors and one color per top-level module.
fn styles(colors: usize) -> String {
    let mut css = String::from(
        ":root{--bg:#0d1117;--ink:#e6edf3;--mute:#8b949e;--rule:#30363d}\n\
         @media (prefers-color-scheme:light){:root{--bg:#fbfbfa;--ink:#1f2328;--mute:#656d76;--rule:#d0d7de}}\n\
         .bg{fill:var(--bg)}\n\
         text{font-family:ui-sans-serif,-apple-system,\"SF Pro Text\",\"Helvetica Neue\",Arial,sans-serif;fill:var(--ink)}\n\
         .title{font-size:26px;font-weight:650;letter-spacing:-.01em}\n\
         .sub{font-size:13px;fill:var(--mute)}\n\
         .note{font-size:11.5px;fill:var(--mute)}\n\
         .top-h{font-size:10.5px;font-weight:600;letter-spacing:.08em;text-transform:uppercase;fill:var(--mute)}\n\
         .top-i{font-size:12px}\n\
         .top-n{font-size:12px;fill:var(--mute);font-variant-numeric:tabular-nums}\n\
         .l{text-anchor:middle;paint-order:stroke;stroke:var(--bg);stroke-width:3px;stroke-linejoin:round;font-weight:500}\n\
         .s{text-anchor:middle;fill:var(--mute);paint-order:stroke;stroke:var(--bg);stroke-width:3px}\n\
         .bubble{fill:var(--c);fill-opacity:.055;stroke:var(--c);stroke-opacity:.3;stroke-width:1}\n\
         .gl{font-size:11px;font-weight:650;letter-spacing:.06em;text-anchor:middle;fill:var(--c);fill-opacity:.9;text-transform:uppercase}\n\
         .e{fill:none;stroke:var(--c);pointer-events:none;stroke-linecap:round}\n\
         .n circle{fill:var(--c);stroke:var(--bg);stroke-width:1.5;cursor:pointer}\n\
         .n:hover circle{stroke:var(--ink)}\n\
         .hover .e{opacity:.12}.hover .n{opacity:.22}\n\
         .hover .e.hl{opacity:1;stroke-opacity:.95}.hover .n.hl{opacity:1}\n",
    );
    for i in 0..colors {
        let hue = (20 + 47 * i) % 360;
        let (dark, light) = if i % 2 == 0 { (66, 44) } else { (72, 38) };
        let _ = writeln!(css, ".c{i}{{--c:hsl({hue} 68% {dark}%)}}");
        let _ = writeln!(
            css,
            "@media (prefers-color-scheme:light){{.c{i}{{--c:hsl({hue} 70% {light}%)}}}}"
        );
    }
    format!("<style>\n{css}</style>\n")
}

/// One arrowhead per color.
fn markers(colors: usize) -> String {
    let mut out = String::from("<defs>\n");
    for i in 0..colors {
        let _ = writeln!(
            out,
            "<marker id=\"a{i}\" class=\"c{i}\" viewBox=\"0 0 8 8\" refX=\"7\" refY=\"4\" markerWidth=\"7\" markerHeight=\"7\" markerUnits=\"userSpaceOnUse\" orient=\"auto\"><path d=\"M0.5,0.8 L7.2,4 L0.5,7.2 z\" fill=\"var(--c)\" fill-opacity=\".85\"/></marker>"
        );
    }
    out.push_str("</defs>\n");
    out
}

fn header(d: &Drawn) -> String {
    let graph = &d.graph;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "<text class=\"title\" x=\"{MARGIN}\" y=\"54\">{}</text>",
        escape(&graph.title)
    );
    let _ = writeln!(
        out,
        "<text class=\"sub\" x=\"{MARGIN}\" y=\"78\">{}</text>",
        escape(&graph.subtitle)
    );
    let counts = format!(
        "{} nodes \u{b7} {} edges",
        graph.nodes.len(),
        graph.edges.len()
    );
    let mut lines = vec![counts];
    lines.extend(d.style.notes.iter().cloned());
    for (i, line) in lines.iter().enumerate() {
        #[allow(clippy::cast_precision_loss)]
        let y = 100.0 + i as f64 * 16.0;
        let _ = writeln!(
            out,
            "<text class=\"note\" x=\"{MARGIN}\" y=\"{y}\">{}</text>",
            escape(line)
        );
    }
    out.push_str(&widest(d));
    out
}

/// The list of the nodes with the widest blast radius, on the right.
fn widest(d: &Drawn) -> String {
    let x = d.size().0 - MARGIN;
    let mut out = format!(
        "<text class=\"top-h\" x=\"{x}\" y=\"34\" text-anchor=\"end\">Widest blast radius</text>\n"
    );
    for (row, i) in d.metrics.widest(5).into_iter().enumerate() {
        #[allow(clippy::cast_precision_loss)]
        let y = 56.0 + row as f64 * 17.0;
        let node = &d.graph.nodes[i];
        let name = escape(&format!("{} {}", node.label, small(&node.sub)));
        let _ = writeln!(
            out,
            "<text class=\"top-n\" x=\"{x}\" y=\"{y}\" text-anchor=\"end\"><tspan class=\"top-i\" fill=\"var(--ink)\">{name}</tspan>  {}</text>",
            d.metrics.blast[i]
        );
    }
    out
}

/// A short form of a second line, for the list of the widest nodes.
fn small(sub: &str) -> String {
    if sub.is_empty() {
        String::new()
    } else {
        format!("\u{b7} {sub}")
    }
}

/// The circles of the groups, with their names.
fn bubbles(d: &Drawn) -> String {
    let (_, first) = d.graph.group_indices();
    let mut out = String::from("<g class=\"bubbles\">\n");
    for (g, bubble) in d.placed.bubbles.iter().enumerate() {
        let Some(b) = bubble else {
            continue;
        };
        let node = &d.graph.nodes[first[g]];
        let (x, y) = d.at(b.center);
        let _ = writeln!(
            out,
            "<g class=\"c{}\"><circle class=\"bubble\" cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"{:.1}\"/><text class=\"gl\" x=\"{x:.1}\" y=\"{:.1}\">{}</text></g>",
            node.color,
            b.radius,
            y - b.radius - 6.0,
            escape(&node.group_label)
        );
    }
    out.push_str("</g>\n");
    out
}

/// One edge as a curve. It starts and ends at the rim of the two circles. The
/// curve bends to the left of the direction, so two opposite edges do not
/// lie on each other.
fn edge_path(d: &Drawn, edge: &Edge) -> String {
    let a = d.at(d.placed.pos[edge.from]);
    let b = d.at(d.placed.pos[edge.to]);
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx.hypot(dy).max(1e-6);
    let (ux, uy) = (dx / length, dy / length);
    let (gap_a, gap_b) = (d.visual[edge.from] + 1.0, d.visual[edge.to] + 2.0);
    let start = (a.0 + ux * gap_a, a.1 + uy * gap_a);
    let end = (b.0 - ux * gap_b, b.1 - uy * gap_b);
    let bend = (length * 0.14).clamp(2.0, 70.0);
    let control = ((a.0 + b.0) / 2.0 + uy * bend, (a.1 + b.1) / 2.0 - ux * bend);
    let weight = f64::from(edge.weight);
    let width = (0.5 + 0.42 * (1.0 + weight).ln()).min(3.2);
    let opacity = (0.13 + 0.075 * (1.0 + weight).ln()).min(0.62);
    let dashed = edge
        .kinds
        .keys()
        .all(|k| matches!(*k, "param" | "return" | "bound"));
    let color = d.graph.nodes[edge.from].color;
    format!(
        "<path class=\"e c{color}\" data-f=\"{}\" data-t=\"{}\" d=\"M{:.1},{:.1} Q{:.1},{:.1} {:.1},{:.1}\" stroke-width=\"{width:.2}\" stroke-opacity=\"{opacity:.2}\"{} marker-end=\"url(#a{color})\"><title>{}</title></path>\n",
        edge.from,
        edge.to,
        start.0,
        start.1,
        control.0,
        control.1,
        end.0,
        end.1,
        if dashed {
            " stroke-dasharray=\"5 4\""
        } else {
            ""
        },
        escape(&edge_title(&d.graph, edge)),
    )
}

fn edge_title(graph: &Graph, edge: &Edge) -> String {
    let kinds: Vec<String> = edge.kinds.iter().map(|(k, n)| format!("{k} {n}")).collect();
    format!(
        "{} \u{2192} {}\n{}",
        graph.nodes[edge.from].label,
        graph.nodes[edge.to].label,
        kinds.join(", ")
    )
}

/// The hover behavior. A node lights up with its edges and its neighbors.
const SCRIPT: &str = "<script><![CDATA[
(function () {
  var root = document.documentElement;
  var nodes = {}, edges = document.querySelectorAll('.e');
  Array.prototype.forEach.call(document.querySelectorAll('.n'), function (n) { nodes[n.getAttribute('data-i')] = n; });
  function mark(id, on) {
    var self = nodes[id];
    if (!self) { return; }
    root.classList.toggle('hover', on);
    self.classList.toggle('hl', on);
    Array.prototype.forEach.call(edges, function (e) {
      var f = e.getAttribute('data-f'), t = e.getAttribute('data-t');
      if (f !== id && t !== id) { return; }
      e.classList.toggle('hl', on);
      nodes[f].classList.toggle('hl', on);
      nodes[t].classList.toggle('hl', on);
    });
  }
  Object.keys(nodes).forEach(function (id) {
    nodes[id].addEventListener('mouseenter', function () { mark(id, true); });
    nodes[id].addEventListener('mouseleave', function () { mark(id, false); });
  });
})();
]]></script>
";

/// Escape the characters that XML and HTML reserve.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::model::EdgeSet;

    fn sample() -> (Graph, Metrics) {
        let node = |label: &str, group: &str| Node {
            label: label.to_string(),
            sub: format!("{label}.rs"),
            group: group.to_string(),
            group_label: group.to_string(),
            color: usize::from(group == "b"),
            detail: format!("{label} <&>"),
        };
        let mut edges = EdgeSet::default();
        edges.add(0, 1, "use");
        edges.add(2, 1, "param");
        let graph = Graph {
            title: "Sample & test".to_string(),
            subtitle: "a \u{2192} b".to_string(),
            nodes: vec![node("a", "a"), node("b", "a"), node("c", "b")],
            edges: edges.finish(),
        };
        let metrics = graph.metrics();
        (graph, metrics)
    }

    fn style() -> Style {
        Style {
            base: 5.0,
            scale: 2.0,
            cap: 20.0,
            font: 10.0,
            show_sub: true,
            label_min_fan_in: 0,
            notes: vec![],
        }
    }

    #[test]
    fn draws_a_well_formed_picture() {
        let (graph, metrics) = sample();
        let svg = render(&Drawn::new("modules", graph, metrics, style()));
        assert!(svg.starts_with("<svg "));
        assert!(svg.trim_end().ends_with("</svg>"));
        assert_eq!(svg.matches("class=\"n c").count(), 3);
        assert_eq!(svg.matches("<path class=\"e").count(), 2);
        assert!(svg.contains("Sample &amp; test"));
        assert!(svg.contains("a &lt;&amp;&gt;"));
        assert!(svg.contains("stroke-dasharray"), "a param edge is dashed");
        assert!(
            svg.contains("<circle class=\"bubble\""),
            "group `a` has two nodes"
        );
    }

    #[test]
    fn bigger_fan_in_gives_a_bigger_circle() {
        let (graph, metrics) = sample();
        let (visual, _) = radii(&graph, &metrics, &style());
        assert!(visual[1] > visual[0]);
    }

    #[test]
    fn escapes_xml() {
        assert_eq!(escape("a<b>&\"c\""), "a&lt;b&gt;&amp;&quot;c&quot;");
    }
}
