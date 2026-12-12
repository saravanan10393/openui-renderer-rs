//! The libraries of `tests/reference/libraries.mjs`, defined with this crate's API. Their
//! spec and JSON Schema must equal what the reference's `createLibrary` (with zod)
//! produces for the same definitions.

mod common;

use common::{Tally, canonical, fixture};
use openui_lang::{Action, Component, ComponentGroup, Function, Library, Prop, PropType as Ty};
use serde_json::json;

fn req(name: &str, ty: Ty) -> Prop {
    Prop::required(name, ty)
}

fn opt(name: &str, ty: Ty) -> Prop {
    Prop::optional(name, ty)
}

fn functions() -> Vec<Function> {
    vec![
        Function::new(
            "Percent",
            "A share as a percentage",
            vec![req("part", Ty::Number), req("total", Ty::Number).with_default(json!(100))],
            Some(Ty::String),
        ),
        Function::new("Fail", "", vec![], Some(Ty::String)),
        Function::new("Wrong", "Returns the wrong type", vec![], Some(Ty::String)),
        Function::new("Label", "A label", vec![req("name", Ty::String), opt("upper", Ty::Boolean)], None),
    ]
}

fn ui() -> Library {
    let content = ["Text", "Button", "Input", "Select", "Table", "Chart", "Tag"];
    let stack_children: Vec<&str> = std::iter::once("Card").chain(content).collect();
    let format = Ty::named(
        "Format",
        Ty::object(vec![req("kind", Ty::enumeration(&["number", "percent"])), opt("digits", Ty::Number)]),
    );
    let components = vec![
        Component::new(
            "Stack",
            "Lays children out in a row or column",
            vec![
                req("children", Ty::array(Ty::any_of(&stack_children))),
                opt("direction", Ty::enumeration(&["row", "column"])),
                req("gap", Ty::enumeration(&["s", "m", "l"])).with_default(json!("m")),
            ],
        ),
        Component::new(
            "Card",
            "A card",
            vec![
                req("children", Ty::array(Ty::any_of(&content))),
                opt("title", Ty::String),
                opt("fill", Ty::Union(vec![Ty::String, Ty::component("Grad")])),
            ],
        ),
        Component::new(
            "Text",
            "A line of text",
            vec![
                req("text", Ty::String),
                opt("size", Ty::enumeration(&["s", "m", "l"])),
                req("weight", Ty::Number).with_default(json!(400)),
            ],
        ),
        Component::new("Grad", "", vec![req("from", Ty::String), req("to", Ty::String)]),
        Component::new(
            "Button",
            "A button",
            vec![
                req("label", Ty::String),
                opt("action", Ty::Action),
                opt("variant", Ty::enumeration(&["primary", "ghost"])),
                opt("share", Ty::Union(vec![Ty::action_ref("Copy"), Ty::action_ref("OpenUrl")])),
            ],
        ),
        Component::new(
            "Input",
            "A text field",
            vec![req("name", Ty::String), opt("value", Ty::String).reactive(), opt("placeholder", Ty::String)],
        ),
        Component::new("SelectItem", "", vec![req("value", Ty::String), req("label", Ty::String)]),
        Component::new(
            "Select",
            "A dropdown",
            vec![
                req("name", Ty::String),
                req("items", Ty::array(Ty::component("SelectItem"))),
                opt("value", Ty::String).reactive(),
            ],
        ),
        Component::new("Col", "A table column", vec![req("header", Ty::String), req("values", Ty::array(Ty::Any))]),
        Component::new(
            "Table",
            "A table",
            vec![req("columns", Ty::array(Ty::component("Col"))), req("caption", Ty::String).nullable()],
        ),
        Component::new("Series", "", vec![req("name", Ty::String), req("values", Ty::array(Ty::Number))]),
        Component::new(
            "Chart",
            "A chart",
            vec![
                req("labels", Ty::array(Ty::String)),
                req("series", Ty::array(Ty::component("Series"))),
                opt("format", format),
                opt("kind", Ty::literal("bar")),
            ],
        ),
        Component::new(
            "Tag",
            "A tag with data",
            vec![
                req("label", Ty::String),
                opt("meta", Ty::object(vec![req("id", Ty::Number), opt("note", Ty::String)])),
                opt("scores", Ty::record(Ty::Number)),
                opt("count", Ty::Integer),
                opt("sizes", Ty::array(Ty::enumeration(&["s", "m"]))),
                opt("extra", Ty::Any),
                opt("on", Ty::Boolean),
            ],
        ),
    ];
    Library::new("Stack", components)
        .with_functions(functions())
        .with_actions(vec![
            Action::new(
                "Copy",
                "Copy text to the clipboard",
                vec![req("text", Ty::String), req("format", Ty::enumeration(&["plain", "rich"])).with_default(json!("plain"))],
            ),
            Action::new("Track", "", vec![req("event", Ty::String), opt("data", Ty::Any)]),
        ])
        .with_groups(vec![
            ComponentGroup::new("Layout", &["Stack", "Card"]).with_notes(&["- Stack is the root."]),
            ComponentGroup::new("Content", &["Text", "Tag", "Missing", "Table", "Col"]),
        ])
}

fn plain() -> Library {
    Library::without_root(vec![
        Component::new("List", "A list of notes", vec![req("items", Ty::array(Ty::component("Note"))), opt("title", Ty::String)]),
        Component::new("Note", "A note", vec![req("body", Ty::String), opt("tone", Ty::enumeration(&["info", "warn"]))]),
    ])
}

fn any_components() -> Vec<Component> {
    vec![
        Component::new("R", "Anything", vec![opt("v", Ty::Any), opt("w", Ty::Any)]),
        Component::new("Leaf", "", vec![opt("text", Ty::Any)]),
    ]
}

fn actions() -> Library {
    Library::new(
        "Bar",
        vec![
            Component::new(
                "Bar",
                "A bar of links",
                vec![req("links", Ty::array(Ty::component("Link"))), req("id", Ty::String).with_default(json!("bar"))],
            ),
            Component::new(
                "Link",
                "A link",
                vec![
                    req("label", Ty::String),
                    opt("any", Ty::Action),
                    opt("only", Ty::Union(vec![Ty::action_ref("OpenUrl"), Ty::action_ref("ToAssistant")])),
                    opt("go", Ty::action_ref("Go")),
                ],
            ),
        ],
    )
    .with_actions(vec![Action::new("Go", "Navigate inside the app", vec![req("to", Ty::String)])])
    .with_id("actions-lib")
}

#[test]
fn library_output_matches_reference() {
    let fixture = fixture("library.json");
    let libraries = [
        ("ui", ui()),
        ("plain", plain()),
        ("anyroot", Library::new("R", any_components())),
        ("actions", actions()),
        ("expr", Library::new("R", any_components()).with_functions(functions())),
    ];
    assert_eq!(libraries.len(), fixture.as_object().expect("libraries").len(), "every reference library has a twin");
    let mut tally = Tally::new("library to_spec / to_json_schema");
    for (name, library) in &libraries {
        tally.check(&format!("{name} to_json_schema"), &canonical(&fixture[name]["schema"]), &canonical(&library.to_json_schema()));
        tally.check(&format!("{name} to_spec"), &canonical(&fixture[name]["spec"]), &canonical(&library.to_spec()));
    }
    tally.finish();
}

#[test]
fn reactive_props_are_reported() {
    let library = ui();
    assert!(library.is_reactive("Input", "value"));
    assert!(!library.is_reactive("Input", "name"));
    assert!(!library.is_reactive("Nope", "value"));
}
