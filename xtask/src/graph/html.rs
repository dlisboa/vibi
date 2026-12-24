//! The HTML pages: a guide, and one full-screen page for each graph.
//!
//! - `index.html` (`explainer.html`) explains how to read the graphs, the
//!   metrics and the caveats, and links to the maps.
//! - `modules.html`, `types.html` and `functions.html` (`viewer.html` and
//!   `viewer.js`) hold one graph each. They draw it on a canvas. A page with
//!   the graph as SVG elements was slow: each pan and each hover touched
//!   thousands of DOM nodes.
//!
//! Each page is one file and needs no network. The layout and the metrics are
//! embedded as JSON.

use super::json::quote;
use super::svg::{Drawn, escape};

/// The guide, with `__DATA__` and `__COMMIT__` to fill.
const GUIDE: &str = include_str!("explainer.html");
/// The page of one graph, with `__TITLE__`, `__ABOUT__`, `__DATA__` and `/*__JS__*/` to fill.
const VIEWER: &str = include_str!("viewer.html");
/// The script of the page of one graph.
const VIEWER_JS: &str = include_str!("viewer.js");

/// The text of the "About this map" overlay of each graph.
fn about(key: &str) -> &'static str {
    match key {
        "modules" => include_str!("about_modules.html"),
        "types" => include_str!("about_types.html"),
        _ => include_str!("about_functions.html"),
    }
}

/// Build all pages as `(file name, content)`. `tops` are the names of the
/// colors. `commit` says which version of the code the pages show.
pub fn pages(drawn: &[Drawn], tops: &[String], commit: &str) -> Vec<(String, String)> {
    let mut out = vec![("index.html".to_string(), guide(drawn, commit))];
    for d in drawn {
        let data = safe_for_script(&graph_json(d, tops, commit));
        // `__DATA__` goes last. The data holds text from the code, which could
        // hold any other marker.
        let page = VIEWER
            .replace("__TITLE__", &escape(&d.graph.title))
            .replace("__ABOUT__", about(d.key))
            .replace("/*__JS__*/", &safe_for_script(VIEWER_JS))
            .replace("__DATA__", &data);
        out.push((format!("{}.html", d.key), page));
    }
    out
}

/// A `</script` in a string would end the script early. `<\/` is the same
/// text for JSON and for JavaScript.
fn safe_for_script(text: &str) -> String {
    text.replace("</", "<\\/")
}

/// The guide. It holds only a summary of each graph.
fn guide(drawn: &[Drawn], commit: &str) -> String {
    let parts: Vec<String> = drawn
        .iter()
        .map(|d| {
            let widest = d.metrics.widest(3).into_iter();
            let top: Vec<String> = widest
                .map(|i| {
                    format!(
                        "{{\"l\":{},\"b\":{}}}",
                        quote(&d.graph.nodes[i].label),
                        d.metrics.blast[i]
                    )
                })
                .collect();
            format!(
                "{}:{{\"nodes\":{},\"edges\":{},\"top\":[{}]}}",
                quote(d.key),
                d.graph.nodes.len(),
                d.graph.edges.len(),
                top.join(",")
            )
        })
        .collect();
    let data = safe_for_script(&format!("{{{}}}", parts.join(",")));
    GUIDE
        .replace("__COMMIT__", &escape(commit))
        .replace("__DATA__", &data)
}

fn graph_json(d: &Drawn, tops: &[String], commit: &str) -> String {
    let (group_of, first) = d.graph.group_indices();
    let edges: Vec<String> = d
        .graph
        .edges
        .iter()
        .map(|e| format!("[{},{},{},{}]", e.from, e.to, e.weight, e.kinds_json()))
        .collect();
    let tops: Vec<String> = tops.iter().map(|t| quote(t)).collect();
    format!(
        "{{\"key\":{},\"commit\":{},\"title\":{},\"subtitle\":{},\"size\":[{:.1},{:.1}],\"font\":{},\"showSub\":{},\"tops\":[{}],\"groups\":[{}],\"nodes\":[{}],\"edges\":[{}]}}",
        quote(d.key),
        quote(commit),
        quote(&d.graph.title),
        quote(&d.graph.subtitle),
        d.placed.size.0,
        d.placed.size.1,
        d.style.font,
        d.style.show_sub,
        tops.join(","),
        groups_json(d, &group_of, &first).join(","),
        nodes_json(d, &group_of).join(","),
        edges.join(","),
    )
}

/// One object for each group: its name, color, bubble and number of nodes.
/// `first` is the first node of each group.
fn groups_json(d: &Drawn, group_of: &[usize], first: &[usize]) -> Vec<String> {
    let mut members = vec![0usize; first.len()];
    for g in group_of {
        members[*g] += 1;
    }
    first
        .iter()
        .enumerate()
        .map(|(g, node)| {
            let bubble = d.placed.bubbles[g].map_or("null".to_string(), |b| {
                format!("[{:.1},{:.1},{:.1}]", b.center.0, b.center.1, b.radius)
            });
            format!(
                "{{\"l\":{},\"c\":{},\"b\":{bubble},\"n\":{}}}",
                quote(&d.graph.nodes[*node].group_label),
                d.graph.nodes[*node].color,
                members[g]
            )
        })
        .collect()
}

/// One object for each node: its texts, group, place, radius and metrics.
fn nodes_json(d: &Drawn, group_of: &[usize]) -> Vec<String> {
    let nodes = d.graph.nodes.iter().enumerate();
    nodes
        .map(|(i, node)| {
            let (x, y) = d.placed.pos[i];
            format!(
                "{{\"l\":{},\"s\":{},\"g\":{},\"d\":{},\"c\":{},\"x\":{x:.1},\"y\":{y:.1},\"r\":{:.1},\"fi\":{},\"fo\":{},\"b\":{},\"cl\":{:.4},\"lab\":{}}}",
                quote(&node.label),
                quote(&node.sub),
                group_of[i],
                quote(&node.detail),
                node.color,
                d.visual[i],
                d.metrics.fan_in[i],
                d.metrics.fan_out[i],
                d.metrics.blast[i],
                d.metrics.closeness[i],
                u8::from(d.style.shows_label(d.metrics.fan_in[i])),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::json::{self, Value};
    use crate::graph::model::{EdgeSet, Graph, Node};
    use crate::graph::svg::Style;

    fn drawn() -> Drawn {
        let node = |label: &str, group: &str| Node {
            label: label.to_string(),
            sub: String::new(),
            group: group.to_string(),
            group_label: group.to_string(),
            color: 0,
            detail: format!("{label} </script>"),
        };
        let mut edges = EdgeSet::default();
        edges.add(0, 1, "use");
        let graph = Graph {
            title: "T".to_string(),
            subtitle: "S".to_string(),
            nodes: vec![node("a", "g"), node("b", "g")],
            edges: edges.finish(),
        };
        let metrics = graph.metrics();
        let placed = crate::graph::layout::place(&[0, 0], &[5.0, 5.0], &[(0, 1, 1.0)]);
        Drawn {
            key: "modules",
            graph,
            metrics,
            placed,
            visual: vec![5.0, 7.0],
            style: Style {
                base: 5.0,
                scale: 2.0,
                cap: 20.0,
                font: 10.0,
                show_sub: false,
                label_min_fan_in: 0,
                notes: vec![],
            },
        }
    }

    fn page_of<'a>(pages: &'a [(String, String)], name: &str) -> &'a str {
        &pages.iter().find(|p| p.0 == name).expect("page").1
    }

    /// The JSON between the data tag and its end.
    fn data_of<'a>(html: &'a str, id: &str) -> &'a str {
        let open = format!("id=\"{id}\">");
        let start = html.find(&open).expect("data tag") + open.len();
        &html[start..start + html[start..].find("</script>").expect("end of data")]
    }

    #[test]
    fn writes_a_guide_and_a_page_for_each_graph() {
        let pages = pages(&[drawn()], &["core".to_string()], "abc123");
        let names: Vec<&str> = pages.iter().map(|p| p.0.as_str()).collect();
        assert_eq!(names, vec!["index.html", "modules.html"]);
        for (_, html) in &pages {
            assert!(!html.contains("__DATA__") && !html.contains("__COMMIT__"));
            assert!(!html.contains("__TITLE__") && !html.contains("__ABOUT__"));
            assert!(!html.contains("/*__JS__*/"));
        }
    }

    #[test]
    fn graph_page_holds_valid_json_data() {
        let pages = pages(&[drawn()], &["core".to_string()], "abc123");
        let html = page_of(&pages, "modules.html");
        let graph = json::parse(data_of(html, "graph-data")).expect("valid json");
        assert_eq!(graph.get("key").and_then(Value::as_str), Some("modules"));
        assert_eq!(graph.get("commit").and_then(Value::as_str), Some("abc123"));
        let nodes = graph.get("nodes").and_then(Value::as_array).expect("nodes");
        assert_eq!(nodes.len(), 2);
        assert_eq!(
            nodes[0].get("d").and_then(Value::as_str),
            Some("a </script>")
        );
        assert_eq!(
            graph.get("edges").and_then(Value::as_array).map(<[_]>::len),
            Some(1)
        );
    }

    #[test]
    fn guide_holds_a_summary() {
        let pages = pages(&[drawn()], &[], "abc123");
        let html = page_of(&pages, "index.html");
        let summary = json::parse(data_of(html, "summary")).expect("valid json");
        let modules = summary.get("modules").expect("modules");
        assert_eq!(modules.get("nodes").and_then(Value::as_u64), Some(2));
        assert_eq!(
            modules.get("top").and_then(Value::as_array).map(<[_]>::len),
            Some(2)
        );
        assert!(html.contains("abc123"));
    }

    #[test]
    fn template_ids_are_unique() {
        // `getElementById` takes the first match. A section id that equals the
        // id of the data tag once made a page read prose as JSON.
        for (name, template) in [("guide", GUIDE), ("viewer", VIEWER)] {
            let mut ids: Vec<&str> = template
                .split(" id=\"")
                .skip(1)
                .filter_map(|rest| rest.split('"').next())
                .collect();
            let total = ids.len();
            ids.sort_unstable();
            ids.dedup();
            assert_eq!(ids.len(), total, "an id is used twice in the {name}");
        }
    }

    #[test]
    fn data_and_script_cannot_end_the_script_early() {
        let pages = pages(&[drawn()], &[], "x");
        let html = page_of(&pages, "modules.html");
        assert_eq!(
            html.matches("</script>").count(),
            2,
            "only the two script tags end"
        );
        assert!(!VIEWER_JS.contains("</script"));
    }
}
