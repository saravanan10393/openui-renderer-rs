//! SVG nodes built at run time: elements, attributes, text, and raw markup from a script.
use super::Node;
use fframes::usvgr::svgtree::{AId, Attribute, EId, NestedNodeData, NestedNodeKind, SvgAttributeValue};

// ---------- Building SVG nodes at run time ----------

pub(super) fn at<'a>(name: &str, value: impl Into<SvgAttributeValue<'a>>) -> Option<Attribute<'a>> {
    Some(Attribute { name: AId::from_str(name)?, value: value.into() })
}

pub(super) fn el<'a>(tag: &str, attrs: Vec<Option<Attribute<'a>>>, children: Vec<Node<'a>>) -> Node<'a> {
    Some(NestedNodeData {
        kind: NestedNodeKind::Element { tag_name: EId::from_str(tag)? },
        attrs: attrs.into_iter().flatten().collect::<Vec<_>>().into_boxed_slice(),
        children,
        static_hash: None,
    })
}

pub(super) fn text_node<'a>(text: String) -> Node<'a> {
    Some(NestedNodeData {
        kind: NestedNodeKind::Text(fframes::roxmltree::StringStorage::Owned(text.into())),
        attrs: Box::new([]),
        children: vec![],
        static_hash: None,
    })
}

/// Raw SVG markup, read once. Elements and attributes the renderer does not know are
/// dropped, as are stylesheets and scripts.
pub(super) fn parse_markup(markup: &str) -> Vec<Node<'static>> {
    fn convert(node: fframes::roxmltree::Node<'_, '_>, in_text: bool) -> Node<'static> {
        if node.is_text() {
            let text = node.text().unwrap_or("");
            return (in_text && !text.is_empty()).then(|| text_node(text.to_owned())).flatten();
        }
        if !node.is_element() {
            return None;
        }
        let tag = node.tag_name().name();
        if matches!(tag, "style" | "script" | "a" | "foreignObject") {
            return None;
        }
        let attrs = node
            .attributes()
            .filter(|attr| !matches!(attr.name(), "class" | "xmlns"))
            .map(|attr| at(attr.name(), attr.value().to_owned()))
            .collect();
        let text = in_text || matches!(tag, "text" | "tspan" | "textPath");
        el(tag, attrs, node.children().map(|child| convert(child, text)).collect())
    }

    let wrapped = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\">{markup}</svg>"
    );
    match fframes::roxmltree::Document::parse(&wrapped) {
        Ok(document) => document.root_element().children().map(|child| convert(child, false)).collect(),
        Err(error) => {
            eprintln!("Svg layer skipped, its markup is not valid XML: {error}");
            vec![]
        }
    }
}
