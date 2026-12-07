//! Trợ lý AI chạy local (Ollama / llama.cpp server / LM Studio).

pub mod client;
pub mod embedded;
pub mod tasks;

pub use client::{AiClient, AiConfig, ChatMessage, Provider, SUGGESTED_MODELS};
