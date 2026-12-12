//! OpenUI Lang in Rust.
//!
//! A port of the reference implementation (`@openuidev/lang-core`) without any rendering
//! code: describe a component [`library`], generate the model's system [`prompt`], parse
//! what the model writes ([`parser`]) and evaluate it to a concrete element tree
//! ([`eval`]).
pub mod ast;
pub mod builtins;
pub mod enrich_errors;
pub mod eval;
pub mod expressions;
pub mod js;
pub mod lexer;
pub mod library;
pub mod materialize;
pub mod merge;
pub mod message;
pub mod parser;
pub mod prompt;
pub mod serialize;
pub mod statements;
pub mod validation;
pub mod value;

pub use ast::{AstNode, RefType, Statement};
pub use enrich_errors::enrich_errors;
pub use eval::{Evaluated, NoHost, OpenUIError, ProgramHost, evaluate_program};
pub use library::{Action, Component, ComponentGroup, Function, Library, Prop, PropType};
pub use merge::{merge_statements, merge_statements_with_root};
pub use message::{BuildMessageInput, ParsedMessage, build_message, parse_message};
pub use parser::{MutationStatementInfo, ParseMeta, ParseResult, Parser, QueryStatementInfo, StreamingParser};
pub use prompt::{PromptOptions, Tool, ToolSpec, generate_system_prompt};
pub use serialize::{json_to_openui, serialize_ast_node};
pub use validation::{ParamMap, Severity, ValidationError, ValidationErrorCode};
pub use value::{ElementNode, JsMap, Object, Value};

/// The README's examples, compiled and run as doc tests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
