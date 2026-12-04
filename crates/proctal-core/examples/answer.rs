//! Streams one answer to stdout.
//!
//! PROCTAL_ENDPOINT=https://x.openai.azure.com PROCTAL_KEY=... PROCTAL_MODEL=gpt-5.1 \
//!   [PROCTAL_PROVIDER=azure|openai] cargo run -p proctal-core --example answer -- "your question"
//! Ctrl-C cancels the stream.

use std::io::Write;
use std::sync::{Arc, Mutex};

use futures::StreamExt;
use proctal_core::providers::DefaultProviderFactory;
use proctal_core::{
    AnswerEvent, AnswerRequest, AppPreferences, ChatMessage, ProctalError, ProviderFactory,
    ProviderKind, Reasoning, Result, Role, SecretStore,
};
use tokio_util::sync::CancellationToken;

struct EnvSecret(Mutex<Option<String>>);

impl SecretStore for EnvSecret {
    fn get(&self, _account: &str) -> Result<Option<String>> {
        Ok(self
            .0
            .lock()
            .map_err(|_| ProctalError::Storage("poisoned".into()))?
            .clone())
    }
    fn set(&self, _account: &str, value: Option<&str>) -> Result<()> {
        *self
            .0
            .lock()
            .map_err(|_| ProctalError::Storage("poisoned".into()))? = value.map(Into::into);
        Ok(())
    }
}

fn env(name: &str) -> std::result::Result<String, String> {
    std::env::var(name).map_err(|_| format!("set {name}"))
}

#[tokio::main(flavor = "multi_thread")]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

async fn run() -> std::result::Result<(), String> {
    let provider = match env("PROCTAL_PROVIDER")
        .unwrap_or_default()
        .to_lowercase()
        .as_str()
    {
        "openai" => ProviderKind::OpenAi,
        _ => ProviderKind::Azure,
    };
    let prefs = AppPreferences {
        provider,
        endpoint: env("PROCTAL_ENDPOINT")?,
        answer_model: env("PROCTAL_MODEL")?,
        reasoning: Reasoning::None,
        ..Default::default()
    };
    let secrets = Arc::new(EnvSecret(Mutex::new(Some(env("PROCTAL_KEY")?))));
    let answer = DefaultProviderFactory::new(secrets)
        .and_then(|f| f.answer(&prefs))
        .map_err(|e| e.to_string())?;

    let question = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "Explain what a mutex is in two sentences.".into());
    let req = AnswerRequest {
        model: prefs.answer_model.clone(),
        reasoning: prefs.reasoning,
        instructions: "You are an interview practice coach. Answer concisely in Markdown.".into(),
        messages: vec![ChatMessage {
            role: Role::User,
            text: question,
        }],
        images: vec![],
        json_schema: None,
    };

    let cancel = CancellationToken::new();
    let c2 = cancel.clone();
    tokio::spawn(async move {
        let _ = tokio::signal::ctrl_c().await;
        c2.cancel();
    });

    let mut stream = answer.stream(req, cancel);
    let mut out = std::io::stdout();
    while let Some(ev) = stream.next().await {
        match ev.map_err(|e| e.to_string())? {
            AnswerEvent::Delta(t) => {
                let _ = write!(out, "{t}");
                let _ = out.flush();
            }
            AnswerEvent::Done { usage, tier } => {
                println!("\n[done] usage={usage:?} tier={tier:?}");
            }
        }
    }
    Ok(())
}
