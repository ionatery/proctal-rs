//! Prompt builder, context retriever, fast/deep routing and the practice rubric (A1b).

pub mod instructions;
pub mod practice;
pub mod retriever;
pub mod route;
pub mod suggestions;

pub use instructions::{
    build_instructions, build_user_message, PromptMode, MAX_CUSTOM_INSTRUCTIONS,
};
pub use retriever::{keyword_hints, ContextRetriever, Passage};
pub use route::{route, Route, RouteKind};
