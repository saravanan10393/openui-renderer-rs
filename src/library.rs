//! A component library: the components a program may use, the positional arguments
//! each one takes, and optionally the library's own functions and actions.
//!
//! Argument order matters. OpenUI Lang calls are positional, so props are an ordered
//! list and both outputs keep that order. [`Library::to_spec`] and
//! [`Library::to_json_schema`] produce what the reference's `createLibrary(...)` produces
//! for the equivalent zod definitions (zod 4.6).
use serde_json::{Map, Value, json};

/// The type of one argument.
#[derive(Debug, Clone, PartialEq)]
pub enum PropType {
    String,
    Number,
    /// A whole number. Reads as `number` in signatures.
    Integer,
    Boolean,
    /// One of a fixed set of strings.
    Enum(Vec<String>),
    /// Another component of the library, by name.
    Component(String),
    /// Any one of several components.
    AnyOf(Vec<String>),
    /// Any one of several types, for example a colour string or a gradient component.
    Union(Vec<PropType>),
    Array(Box<PropType>),
    /// Anything.
    Any,
    /// Exactly this string.
    Literal(String),
    /// An inline object with named fields.
    Object(Vec<Prop>),
    /// An object with arbitrary string keys and values of one type.
    Record(Box<PropType>),
    /// An action: one `@step`, or `Action([...])` with several.
    Action,
    /// Only the named action: a library action, or the built-in `OpenUrl` or
    /// `ToAssistant`. Use inside [`PropType::Union`] to allow a few.
    ActionRef(String),
    /// A shared type with a name: signatures print the name, and the JSON Schema defines
    /// it once in `$defs`.
    Named(String, Box<PropType>),
}

impl PropType {
    pub fn enumeration(values: &[&str]) -> Self {
        PropType::Enum(values.iter().map(|value| (*value).to_owned()).collect())
    }

    pub fn component(name: &str) -> Self {
        PropType::Component(name.to_owned())
    }

    pub fn any_of(names: &[&str]) -> Self {
        PropType::AnyOf(names.iter().map(|name| (*name).to_owned()).collect())
    }

    pub fn array(items: PropType) -> Self {
        PropType::Array(Box::new(items))
    }

    pub fn literal(value: &str) -> Self {
        PropType::Literal(value.to_owned())
    }

    pub fn object(fields: Vec<Prop>) -> Self {
        PropType::Object(fields)
    }

    pub fn record(values: PropType) -> Self {
        PropType::Record(Box::new(values))
    }

    pub fn action_ref(name: &str) -> Self {
        PropType::ActionRef(name.to_owned())
    }

    pub fn named(name: &str, ty: PropType) -> Self {
        PropType::Named(name.to_owned(), Box::new(ty))
    }

    /// Whether the reference's underlying zod schema is a union, which decides the
    /// parentheses in an array signature. An enum is not one.
    fn is_union(&self) -> bool {
        match self {
            PropType::AnyOf(_) | PropType::Union(_) | PropType::Action => true,
            PropType::Named(_, inner) => inner.is_union(),
            _ => false,
        }
    }

    /// How the type reads in a signature shown to the model.
    pub fn signature(&self) -> String {
        match self {
            PropType::String => "string".into(),
            PropType::Number | PropType::Integer => "number".into(),
            PropType::Boolean => "boolean".into(),
            PropType::Any => "any".into(),
            PropType::Enum(values) => values.iter().map(|value| format!("\"{value}\"")).collect::<Vec<_>>().join(" | "),
            PropType::Literal(value) => format!("\"{value}\""),
            PropType::Component(name) | PropType::Named(name, _) => name.clone(),
            PropType::AnyOf(names) => names.join(" | "),
            PropType::Union(types) => types.iter().map(PropType::signature).collect::<Vec<_>>().join(" | "),
            PropType::Array(items) => {
                if items.is_union() {
                    format!("({})[]", items.signature())
                } else {
                    format!("{}[]", items.signature())
                }
            }
            PropType::Object(fields) => {
                format!("{{{}}}", fields.iter().map(Prop::signature).collect::<Vec<_>>().join(", "))
            }
            PropType::Record(values) => format!("Record<string, {}>", values.signature()),
            PropType::Action => "ActionExpression".into(),
            PropType::ActionRef(name) => format!("@{name}"),
        }
    }

    /// The type as a JSON Schema fragment. Components, actions and named types are
    /// `$ref`s into the library schema's `$defs`.
    pub fn json_schema(&self) -> Value {
        let reference = |name: &str| json!({ "$ref": format!("#/$defs/{name}") });
        match self {
            PropType::String => json!({ "type": "string" }),
            PropType::Number => json!({ "type": "number" }),
            // The bounds zod writes for `z.number().int()`: the safe integer range.
            PropType::Integer => {
                json!({ "type": "integer", "minimum": -9_007_199_254_740_991_i64, "maximum": 9_007_199_254_740_991_i64 })
            }
            PropType::Boolean => json!({ "type": "boolean" }),
            PropType::Any => json!({}),
            PropType::Enum(values) => json!({ "type": "string", "enum": values }),
            PropType::Literal(value) => json!({ "type": "string", "const": value }),
            PropType::Component(name) | PropType::ActionRef(name) | PropType::Named(name, _) => reference(name),
            PropType::Action => reference("ActionExpression"),
            PropType::AnyOf(names) => json!({ "anyOf": names.iter().map(|name| reference(name)).collect::<Vec<_>>() }),
            PropType::Union(types) => compact_type_union(types.iter().map(PropType::json_schema).collect()),
            PropType::Array(items) => json!({ "type": "array", "items": items.json_schema() }),
            PropType::Object(fields) => object_schema(fields, None, &mut |ty| ty.json_schema()),
            PropType::Record(values) => json!({
                "type": "object",
                "propertyNames": { "type": "string" },
                "additionalProperties": values.json_schema(),
            }),
        }
    }
}

/// `anyOf: [{type: "a"}, {type: "b"}]` is written `type: ["a", "b"]`, as zod does. Only
/// branches that are a bare type qualify.
fn compact_type_union(options: Vec<Value>) -> Value {
    let mut types: Vec<Value> = Vec::new();
    for option in &options {
        let bare = option.as_object().filter(|o| o.len() == 1).and_then(|o| o.get("type"));
        let members: Vec<&Value> = match bare {
            Some(Value::Array(members)) => members.iter().collect(),
            Some(single @ Value::String(_)) => vec![single],
            _ => return json!({ "anyOf": options }),
        };
        for member in members {
            if !types.contains(member) {
                types.push(member.clone());
            }
        }
    }
    match types.len() {
        0 => json!({ "anyOf": options }),
        1 => json!({ "type": types[0] }),
        _ => json!({ "type": types }),
    }
}

fn object_schema(fields: &[Prop], description: Option<&str>, schema_of: &mut dyn FnMut(&PropType) -> Value) -> Value {
    let mut properties = Map::new();
    for field in fields {
        properties.insert(field.name.clone(), field.json_schema_with(schema_of));
    }
    let required: Vec<&str> = fields.iter().filter(|f| f.required).map(|f| f.name.as_str()).collect();
    let mut out = Map::new();
    out.insert("type".into(), json!("object"));
    out.insert("properties".into(), Value::Object(properties));
    if !required.is_empty() {
        out.insert("required".into(), json!(required));
    }
    out.insert("additionalProperties".into(), json!(false));
    if let Some(description) = description.filter(|d| !d.is_empty()) {
        out.insert("description".into(), json!(description));
    }
    Value::Object(out)
}

/// One positional argument of a component, or one field of an object type.
#[derive(Debug, Clone, PartialEq)]
pub struct Prop {
    pub name: String,
    pub ty: PropType,
    /// Listed in the schema's `required`.
    pub required: bool,
    /// Used when the value is missing, null or invalid.
    pub default: Option<Value>,
    /// `null` is an accepted value.
    pub nullable: bool,
    /// A `$binding` prop: it accepts a `$variable` for two-way binding.
    pub reactive: bool,
}

impl Prop {
    pub fn required(name: &str, ty: PropType) -> Self {
        Prop { name: name.to_owned(), ty, required: true, default: None, nullable: false, reactive: false }
    }

    pub fn optional(name: &str, ty: PropType) -> Self {
        Prop { required: false, ..Prop::required(name, ty) }
    }

    /// Give the prop a default value. A required prop with a default stays in the
    /// schema's `required` list (the parser fills the default in) and reads as optional
    /// in the signature, as with zod's `.default()`.
    pub fn with_default(mut self, value: Value) -> Self {
        self.default = Some(value);
        self
    }

    /// Accept `null` as a value. The signature then shows the prop as optional.
    pub fn nullable(mut self) -> Self {
        self.nullable = true;
        self
    }

    /// Mark the prop as a `$binding` prop.
    pub fn reactive(mut self) -> Self {
        self.reactive = true;
        self
    }

    fn is_optional_in_signature(&self) -> bool {
        !self.required || self.default.is_some() || self.nullable
    }

    /// `name: type` or `name?: type`.
    pub fn signature(&self) -> String {
        let ty = if self.reactive { format!("$binding<{}>", self.ty.signature()) } else { self.ty.signature() };
        format!("{}{}: {ty}", self.name, if self.is_optional_in_signature() { "?" } else { "" })
    }

    fn json_schema_with(&self, schema_of: &mut dyn FnMut(&PropType) -> Value) -> Value {
        let mut schema = schema_of(&self.ty);
        if self.nullable {
            schema = compact_type_union(vec![schema, json!({ "type": "null" })]);
        }
        match (&self.default, schema) {
            (Some(default), Value::Object(body)) => {
                let mut out = Map::new();
                out.insert("default".into(), default.clone());
                out.extend(body);
                Value::Object(out)
            }
            (_, schema) => schema,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Component {
    pub name: String,
    /// Shown to the model next to the signature.
    pub description: String,
    pub props: Vec<Prop>,
}

fn call_signature(name: &str, params: &[Prop]) -> String {
    format!("{name}({})", params.iter().map(Prop::signature).collect::<Vec<_>>().join(", "))
}

impl Component {
    pub fn new(name: &str, description: &str, props: Vec<Prop>) -> Self {
        Component { name: name.to_owned(), description: description.to_owned(), props }
    }

    /// `Name(first: string, second?: number)`
    pub fn signature(&self) -> String {
        call_signature(&self.name, &self.props)
    }
}

/// A library function, called as `@Name(...)` in programs. The implementation lives in
/// the host (see [`RuntimeFunction`](crate::eval::RuntimeFunction)).
#[derive(Debug, Clone, PartialEq)]
pub struct Function {
    pub name: String,
    pub description: String,
    /// Positional parameters.
    pub params: Vec<Prop>,
    /// The return type, shown in the signature and checked at runtime.
    pub returns: Option<PropType>,
}

impl Function {
    pub fn new(name: &str, description: &str, params: Vec<Prop>, returns: Option<PropType>) -> Self {
        Function { name: name.to_owned(), description: description.to_owned(), params, returns }
    }

    /// `Name(a: number) → string`
    pub fn signature(&self) -> String {
        let signature = call_signature(&self.name, &self.params);
        match &self.returns {
            Some(returns) => format!("{signature} → {}", returns.signature()),
            None => signature,
        }
    }
}

/// A library action, used as an `@Name(...)` step in action props.
#[derive(Debug, Clone, PartialEq)]
pub struct Action {
    pub name: String,
    pub description: String,
    pub params: Vec<Prop>,
}

impl Action {
    pub fn new(name: &str, description: &str, params: Vec<Prop>) -> Self {
        Action { name: name.to_owned(), description: description.to_owned(), params }
    }

    pub fn signature(&self) -> String {
        call_signature(&self.name, &self.params)
    }
}

/// A named group of components, listed under its own heading in the prompt.
#[derive(Debug, Clone, PartialEq)]
pub struct ComponentGroup {
    pub name: String,
    pub components: Vec<String>,
    /// Lines printed after the group's signatures.
    pub notes: Vec<String>,
}

impl ComponentGroup {
    pub fn new(name: &str, components: &[&str]) -> Self {
        ComponentGroup {
            name: name.to_owned(),
            components: components.iter().map(|c| (*c).to_owned()).collect(),
            notes: Vec::new(),
        }
    }

    pub fn with_notes(mut self, notes: &[&str]) -> Self {
        self.notes = notes.iter().map(|n| (*n).to_owned()).collect();
        self
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Library {
    /// The component a program's `root` statement must be.
    pub root: Option<String>,
    pub components: Vec<Component>,
    pub component_groups: Vec<ComponentGroup>,
    pub functions: Vec<Function>,
    pub actions: Vec<Action>,
    pub id: Option<String>,
}

/// `$defs` under construction, in the order zod emits them: first seen, depth first.
struct Defs<'a> {
    library: &'a Library,
    entries: Vec<(String, Value)>,
    named: Vec<(String, PropType)>,
}

impl Defs<'_> {
    fn reference(name: &str) -> Value {
        json!({ "$ref": format!("#/$defs/{name}") })
    }

    fn has(&self, name: &str) -> bool {
        self.entries.iter().any(|(n, _)| n == name)
    }

    /// Reserve `name`'s position, then fill in its body (which may refer back to it).
    fn define(&mut self, name: &str, body: impl FnOnce(&mut Self) -> Value) {
        if self.has(name) {
            return;
        }
        let at = self.entries.len();
        self.entries.push((name.to_owned(), Value::Null));
        let body = body(self);
        self.entries[at].1 = body;
    }

    fn is_taken(&self, name: &str) -> bool {
        self.library.components.iter().any(|c| c.name == name)
            || self.library.actions.iter().any(|a| a.name == name)
            || crate::builtins::ACTION_DEF_NAMES.contains(&name)
    }

    fn action_ref(&mut self, name: &str) -> Value {
        let library = self.library;
        if let Some(action) = library.actions.iter().find(|a| a.name == name) {
            self.define(name, |defs| {
                json!({
                    "type": "object",
                    "properties": {
                        "type": { "type": "string", "const": action.name },
                        "params": object_schema(&action.params, None, &mut |ty| defs.schema(ty)),
                    },
                    "required": ["type", "params"],
                    "additionalProperties": false,
                })
            });
        } else if let Some(body) = builtin_action_def(name) {
            self.define(name, |_| body);
        }
        Self::reference(name)
    }

    fn schema(&mut self, ty: &PropType) -> Value {
        let library = self.library;
        match ty {
            PropType::Component(name) => {
                if let Some(component) = library.components.iter().find(|c| &c.name == name) {
                    self.define(name, |defs| {
                        object_schema(&component.props, Some(&component.description), &mut |ty| defs.schema(ty))
                    });
                }
                Self::reference(name)
            }
            PropType::AnyOf(names) => {
                json!({ "anyOf": names.iter().map(|n| self.schema(&PropType::Component(n.clone()))).collect::<Vec<_>>() })
            }
            PropType::Union(types) => compact_type_union(types.iter().map(|t| self.schema(t)).collect()),
            PropType::Array(items) => json!({ "type": "array", "items": self.schema(items) }),
            PropType::Object(fields) => object_schema(fields, None, &mut |ty| self.schema(ty)),
            PropType::Record(values) => json!({
                "type": "object",
                "propertyNames": { "type": "string" },
                "additionalProperties": self.schema(values),
            }),
            PropType::Action => {
                if !library.components.iter().any(|c| c.name == "ActionExpression") {
                    self.define("ActionExpression", |_| action_expression_def());
                }
                Self::reference("ActionExpression")
            }
            PropType::ActionRef(name) => self.action_ref(name),
            PropType::Named(name, inner) => {
                // A name already used by a component, an action or a different type
                // cannot be a second `$defs` entry: that type is written inline.
                let owner = self.named.iter().find(|(n, _)| n == name).map(|(_, t)| t.clone());
                if self.is_taken(name) || owner.as_ref().is_some_and(|t| t != &**inner) {
                    return self.schema(inner);
                }
                if owner.is_none() {
                    self.named.push((name.clone(), (**inner).clone()));
                }
                self.define(name, |defs| defs.schema(inner));
                Self::reference(name)
            }
            other => other.json_schema(),
        }
    }
}

fn builtin_action_def(name: &str) -> Option<Value> {
    match name {
        "OpenUrl" => Some(json!({
            "type": "object",
            "properties": { "type": { "type": "string", "const": "open_url" }, "url": { "type": "string" } },
            "required": ["type", "url"],
            "additionalProperties": false,
        })),
        "ToAssistant" => Some(json!({
            "type": "object",
            "properties": {
                "type": { "type": "string", "const": "continue_conversation" },
                "context": { "type": "string" },
            },
            "required": ["type"],
            "additionalProperties": false,
        })),
        _ => None,
    }
}

/// The legacy `{ type, ... }` action objects an action prop also accepts.
fn action_expression_def() -> Value {
    json!({
        "anyOf": [
            builtin_action_def("OpenUrl"),
            builtin_action_def("ToAssistant"),
            {
                "type": "object",
                "properties": {
                    "type": { "type": "string" },
                    "params": { "type": "object", "propertyNames": { "type": "string" }, "additionalProperties": {} },
                },
                "required": ["type"],
                "additionalProperties": false,
            },
        ]
    })
}

impl Library {
    pub fn new(root: &str, components: Vec<Component>) -> Self {
        Library {
            root: Some(root.to_owned()),
            components,
            component_groups: Vec::new(),
            functions: Vec::new(),
            actions: Vec::new(),
            id: None,
        }
    }

    /// A library with no designated root component.
    pub fn without_root(components: Vec<Component>) -> Self {
        Library { root: None, ..Library::new("", components) }
    }

    pub fn with_groups(mut self, groups: Vec<ComponentGroup>) -> Self {
        self.component_groups = groups;
        self
    }

    pub fn with_functions(mut self, functions: Vec<Function>) -> Self {
        self.functions = functions;
        self
    }

    pub fn with_actions(mut self, actions: Vec<Action>) -> Self {
        self.actions = actions;
        self
    }

    pub fn with_id(mut self, id: &str) -> Self {
        self.id = Some(id.to_owned());
        self
    }

    /// Whether `prop` of `component` is a reactive (`$binding`) prop.
    pub fn is_reactive(&self, component: &str, prop: &str) -> bool {
        self.components
            .iter()
            .find(|c| c.name == component)
            .and_then(|c| c.props.iter().find(|p| p.name == prop))
            .is_some_and(|p| p.reactive)
    }

    /// The library as the prompt generator takes it (the reference's `toSpec()`): a
    /// signature and a description per component, function and action, plus the JSON
    /// Schema under `schema`.
    pub fn to_spec(&self) -> Value {
        let call_spec = |signature: String, description: &str| json!({ "signature": signature, "description": description });
        let mut spec = Map::new();
        if let Some(root) = &self.root {
            spec.insert("root".into(), json!(root));
        }
        let components: Map<String, Value> =
            self.components.iter().map(|c| (c.name.clone(), call_spec(c.signature(), &c.description))).collect();
        spec.insert("components".into(), Value::Object(components));
        if !self.component_groups.is_empty() {
            let groups: Vec<Value> = self
                .component_groups
                .iter()
                .map(|g| {
                    let mut group = Map::new();
                    group.insert("name".into(), json!(g.name));
                    group.insert("components".into(), json!(g.components));
                    if !g.notes.is_empty() {
                        group.insert("notes".into(), json!(g.notes));
                    }
                    Value::Object(group)
                })
                .collect();
            spec.insert("componentGroups".into(), Value::Array(groups));
        }
        if !self.functions.is_empty() {
            let functions: Map<String, Value> =
                self.functions.iter().map(|f| (f.name.clone(), call_spec(f.signature(), &f.description))).collect();
            spec.insert("functions".into(), Value::Object(functions));
        }
        if !self.actions.is_empty() {
            let actions: Map<String, Value> =
                self.actions.iter().map(|a| (a.name.clone(), call_spec(a.signature(), &a.description))).collect();
            spec.insert("actions".into(), Value::Object(actions));
        }
        spec.insert("schema".into(), self.to_json_schema());
        if let Some(id) = &self.id {
            spec.insert("id".into(), json!(id));
        }
        Value::Object(spec)
    }

    /// The library as the parser takes it (the reference's `toJSONSchema()`). The
    /// top-level `properties` keys are the component names, and each definition's
    /// `properties`, in order, are the positional arguments.
    pub fn to_json_schema(&self) -> Value {
        let mut defs = Defs { library: self, entries: Vec::new(), named: Vec::new() };
        let mut names = Map::new();
        for component in &self.components {
            names.insert(component.name.clone(), defs.schema(&PropType::Component(component.name.clone())));
        }
        let call_schema = |defs: &mut Defs, description: &str, params: &[Prop], returns: Option<&PropType>| {
            let mut out = Map::new();
            out.insert("description".into(), json!(description));
            out.insert("params".into(), object_schema(params, None, &mut |ty| defs.schema(ty)));
            if let Some(returns) = returns {
                out.insert("returns".into(), defs.schema(returns));
            }
            Value::Object(out)
        };
        // Action `$defs` exist only where a prop refers to them, so the calls are
        // rendered against a scratch copy of the definitions.
        let mut scratch = Defs { library: self, entries: defs.entries.clone(), named: defs.named.clone() };
        let functions: Map<String, Value> = self
            .functions
            .iter()
            .map(|f| (f.name.clone(), call_schema(&mut scratch, &f.description, &f.params, f.returns.as_ref())))
            .collect();
        let actions: Map<String, Value> =
            self.actions.iter().map(|a| (a.name.clone(), call_schema(&mut scratch, &a.description, &a.params, None))).collect();

        let mut schema = Map::new();
        schema.insert("$schema".into(), json!("https://json-schema.org/draft/2020-12/schema"));
        schema.insert("type".into(), json!("object"));
        let required: Vec<String> = names.keys().cloned().collect();
        schema.insert("properties".into(), Value::Object(names));
        if !required.is_empty() {
            schema.insert("required".into(), json!(required));
        }
        schema.insert("additionalProperties".into(), json!(false));
        if !defs.entries.is_empty() {
            schema.insert("$defs".into(), Value::Object(defs.entries.into_iter().collect()));
        }
        if !functions.is_empty() {
            schema.insert("functions".into(), Value::Object(functions));
        }
        if !actions.is_empty() {
            schema.insert("actions".into(), Value::Object(actions));
        }
        Value::Object(schema)
    }
}
