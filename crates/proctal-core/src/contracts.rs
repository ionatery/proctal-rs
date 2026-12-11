//! FROZEN CONTRACTS (PLAN §4). Owner: Opus. Changes only via Opus.
//! Agents propose changes in their report; they never edit this file.
//!
//! Everything the UI sees derives `Serialize` + `TS` and is exported to
//! `ui/src/bindings/` by `cargo test -p proctal-core` (see `.cargo/config.toml`).

use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use futures::stream::BoxStream;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;
use ts_rs::TS;
use uuid::Uuid;

pub type Result<T, E = ProctalError> = std::result::Result<T, E>;

// ============================================================================
// Audio
// ============================================================================

/// Frame format every `AudioSourceFactory` stream must produce.
pub const FRAME_SAMPLE_RATE: u32 = 24_000;
pub const FRAME_MS: u32 = 100;
pub const FRAME_SAMPLES: usize = (FRAME_SAMPLE_RATE / 1000 * FRAME_MS) as usize; // 2400

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum Speaker {
    /// System audio (the other side of the call / the video).
    Interviewer,
    /// Microphone.
    Candidate,
}

/// 100 ms of 24 kHz mono little-endian PCM16 (`FRAME_SAMPLES * 2` bytes).
/// `rms` is linear 0.0..=1.0 over the frame, computed by the platform layer.
#[derive(Debug, Clone)]
pub struct AudioFrame {
    pub speaker: Speaker,
    pub pcm16: Bytes,
    pub rms: f32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// Input levels for the UI, 0.0..=1.0. Throttled to 20 Hz by the engine.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct Levels {
    pub interviewer: f32,
    pub candidate: f32,
}

// ============================================================================
// Transcript, context, attachments
// ============================================================================

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CaptionTurn {
    /// Stable per turn; partials and the final share an id.
    #[ts(type = "number")]
    pub id: u64,
    pub speaker: Speaker,
    pub text: String,
    pub is_final: bool,
    #[ts(type = "number")]
    pub started_at_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum DocKind {
    Resume,
    JobDescription,
    Notes,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ContextDocument {
    pub id: Uuid,
    pub title: String,
    pub kind: DocKind,
    /// Extracted text; always user-editable.
    pub text: String,
    #[ts(type = "number")]
    pub imported_at: i64,
}

/// JPEG q0.8, longest side ≤ 2048 px. Never serialised to the UI.
#[derive(Debug, Clone)]
pub struct Attachment {
    pub id: Uuid,
    pub jpeg: Bytes,
    pub width: u32,
    pub height: u32,
}

/// What the UI gets instead of an `Attachment`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct AttachmentThumb {
    pub id: Uuid,
    /// `data:image/jpeg;base64,...`, longest side ≤ 160 px.
    pub data_url: String,
    pub width: u32,
    pub height: u32,
}

// ============================================================================
// Preferences
// ============================================================================

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum ProviderKind {
    #[default]
    Azure,
    OpenAi,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum Reasoning {
    #[default]
    None,
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum ResponseStructure {
    /// Short spoken-style answer.
    Concise,
    /// Headline answer, then supporting detail.
    #[default]
    Structured,
    /// Code first, then explanation.
    CodeFirst,
    /// STAR format for behavioural questions.
    Star,
}

/// Global shortcuts as Tauri accelerator strings, e.g. "F8" or "CmdOrCtrl+Shift+Space".
/// `None` = unbound. Defaults are bare function keys on both platforms.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(default)]
pub struct HotkeyMap {
    pub show_hide: Option<String>,
    pub listen: Option<String>,
    pub answer: Option<String>,
    pub capture: Option<String>,
    pub practice: Option<String>,
    /// Enters "adjust overlay" mode: arrows move, Shift+arrows resize, +/- opacity,
    /// Enter/Esc exits. Arrow keys are registered only while the mode is active.
    pub adjust_overlay: Option<String>,
    /// Enters "navigate overlay" mode: Tab/Shift+Tab (or arrows) move a highlight between the
    /// overlay's controls, Enter/Space presses the highlighted one, PageUp/PageDown scroll the
    /// answer, Esc exits. Keys are registered only while the mode is active; the overlay never
    /// takes focus.
    pub navigate_overlay: Option<String>,
    /// Toggles "overlay focus mode": while on, the overlay accepts typing (it is otherwise
    /// non-activating and never takes keyboard focus). Transient: the mode itself is never saved.
    pub focus_overlay: Option<String>,
    /// Answers from the attached screenshots only, ignoring any spoken question ("Answer from
    /// images" in the overlay's more menu).
    pub answer_images: Option<String>,
}

impl Default for HotkeyMap {
    fn default() -> Self {
        Self {
            focus_overlay: Some("F4".into()),
            answer_images: Some("F3".into()),
            navigate_overlay: Some("F6".into()),
            adjust_overlay: Some("F7".into()),
            show_hide: Some("F8".into()),
            listen: Some("F9".into()),
            answer: Some("F10".into()),
            // macOS binds F11 to Show Desktop (Mission Control), which wins over app shortcuts.
            capture: Some(
                if cfg!(target_os = "macos") {
                    "F5"
                } else {
                    "F11"
                }
                .into(),
            ),
            // Windows reserves F12 for the debugger: RegisterHotKey must not use it.
            practice: cfg!(target_os = "macos").then(|| "F12".to_owned()),
        }
    }
}

pub const PREFS_SCHEMA_VERSION: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct WindowBounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(default)]
pub struct AppPreferences {
    pub schema_version: u32,
    pub provider: ProviderKind,
    /// Base URL; must pass the endpoint allow-list (PLAN §6).
    pub endpoint: String,
    /// Fast answer model / deployment.
    pub answer_model: String,
    /// Deep model / deployment used for harder questions and practice scoring.
    pub deep_model: String,
    pub transcribe_model: String,
    /// `true`: transcription uses the answer connection (provider, endpoint, key).
    /// `false`: it uses `transcribe_provider` / `transcribe_endpoint` and its own key.
    pub transcribe_shared: bool,
    pub transcribe_provider: ProviderKind,
    /// Base URL for realtime transcription when not shared; same allow-list as `endpoint`.
    pub transcribe_endpoint: String,
    /// BCP-47 language hint for transcription, e.g. "en".
    pub language: String,
    pub reasoning: Reasoning,
    pub response_structure: ResponseStructure,
    pub custom_instructions: String,
    pub coding_language: String,
    pub mic_enabled: bool,
    pub output_device: Option<String>,
    pub input_device: Option<String>,
    /// 13..=24.
    pub answer_font_px: u8,
    /// Caption rail text size, 11..=18.
    pub caption_font_px: u8,
    /// Whole-interface scale in percent, 90..=130 (both windows).
    pub ui_scale_pct: u8,
    pub save_history: bool,
    pub auto_answer: bool,
    pub show_captions: bool,
    /// Overlay opacity 0.35..=1.0: whole-window alpha, so the overlay (glass, text and panels)
    /// is see-through and the work behind it shows.
    pub overlay_opacity: f32,
    /// Last overlay position/size in physical pixels; `None` = default placement.
    pub overlay_bounds: Option<WindowBounds>,
    /// Suggest likely interviewer follow-up questions after each answer.
    pub suggest_follow_ups: bool,
    /// In practice, the interviewer may ask one follow-up based on your answer.
    pub practice_follow_ups: bool,
    /// Interpret spoken maths in transcripts ("x squared over two") as LaTeX.
    pub spoken_math: bool,
    pub hotkeys: HotkeyMap,
    /// Hides the overlay from screen capture and screen sharing (macOS `sharingType` none,
    /// Windows `WDA_EXCLUDEFROMCAPTURE`). Off by default.
    pub screen_share_privacy: bool,
}

impl Default for AppPreferences {
    fn default() -> Self {
        Self {
            schema_version: PREFS_SCHEMA_VERSION,
            provider: ProviderKind::Azure,
            endpoint: String::new(),
            answer_model: String::new(),
            deep_model: String::new(),
            transcribe_model: String::new(),
            transcribe_shared: true,
            transcribe_provider: ProviderKind::Azure,
            transcribe_endpoint: String::new(),
            language: "en".into(),
            reasoning: Reasoning::None,
            response_structure: ResponseStructure::Structured,
            custom_instructions: String::new(),
            coding_language: "Python".into(),
            mic_enabled: true,
            output_device: None,
            input_device: None,
            answer_font_px: 17,
            caption_font_px: 13,
            ui_scale_pct: 100,
            save_history: false,
            auto_answer: false,
            show_captions: true,
            // See-through by default; the overlay is also click-through until focus mode.
            overlay_opacity: 0.85,
            overlay_bounds: None,
            suggest_follow_ups: true,
            practice_follow_ups: true,
            spoken_math: true,
            hotkeys: HotkeyMap::default(),
            screen_share_privacy: false,
        }
    }
}

// ============================================================================
// Session state and user actions
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum PracticeStep {
    Asking,
    Answering,
    Scoring,
    Feedback,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "kind", content = "step")]
pub enum SessionPhase {
    #[default]
    Idle,
    Connecting,
    Listening,
    Answering,
    Practice(PracticeStep),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "kind")]
pub enum UserAction {
    ToggleListening,
    /// Answer the assembled question, or `typed` if given.
    Answer {
        typed: Option<String>,
    },
    /// Answer about the attached images.
    AnswerImages,
    /// Cancel whatever is in flight (answer, scoring, connection).
    Cancel,
    /// Image bytes arrive through the raw-body `add_image` command, never JSON.
    #[serde(skip)]
    #[ts(skip)]
    AddImage(Bytes),
    /// Re-attaches an image that was already attached (reordering). Unlike `AddImage` it does
    /// not count as a new screenshot when choosing what the answer shortcut answers.
    #[serde(skip)]
    #[ts(skip)]
    ReAddImage(Bytes),
    RemoveImage {
        id: Uuid,
    },
    ClearImages,
    ClearTranscript,
    /// `count` questions (default 5), grounded in résumé + JD. `mix`: category weights 0..=10
    /// keyed "Behavioural" | "System design" | "Coding"; `None` = balanced.
    StartPractice {
        count: Option<u8>,
        #[serde(default)]
        mix: Option<std::collections::BTreeMap<String, u8>>,
    },
    SubmitPracticeAnswer,
    NextQuestion,
    EndPractice,
    CopyAnswer,
    /// Ask a follow-up about the current answer; the previous Q/A turns are kept as context.
    FollowUp {
        text: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum Permission {
    Microphone,
    SystemAudio,
    ScreenRecording,
}

impl Permission {
    /// User-facing name, sentence case.
    pub fn label(self) -> &'static str {
        match self {
            Permission::Microphone => "Microphone",
            Permission::SystemAudio => "System audio",
            Permission::ScreenRecording => "Screen recording",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum PermissionStatus {
    Granted,
    Denied,
    NotDetermined,
    /// No preflight API (macOS system-audio tap): known only after the first capture.
    Unknown,
}

/// `Display` says what happened and how to fix it (PLAN §5 copy rules).
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, TS)]
#[ts(export)]
#[serde(tag = "kind", content = "detail")]
pub enum ProctalError {
    #[error("Proctal isn't connected yet. Add your endpoint and key in Connection.")]
    NotConfigured,
    #[error("{} access is off. Allow it for Proctal in your system's privacy settings, then try again.", .0.label())]
    PermissionDenied(Permission),
    #[error("System audio is silent. Allow audio capture for Proctal in System Settings › Privacy & Security, then restart listening.")]
    SilentSystemAudio,
    #[error(
        "The endpoint isn't allowed: {0}. Use an https Azure OpenAI or api.openai.com address."
    )]
    InvalidEndpoint(String),
    #[error("Couldn't reach the provider: {0}. Check your connection and endpoint.")]
    Network(String),
    #[error("The provider returned {status}: {message}")]
    Provider { status: u16, message: String },
    #[error("The audio device stopped: {0}. Pick another device in Audio.")]
    Device(String),
    #[error("Couldn't save or load data: {0}")]
    Storage(String),
    #[error("Couldn't import the document: {0}. Paste the text instead.")]
    Import(String),
    #[error("Couldn't capture the screen: {0}. Paste or drop an image instead.")]
    Capture(String),
    #[error(
        "There's nothing to answer yet. Type a question, or listen until the interviewer asks one."
    )]
    NothingToAnswer,
    #[error("No answer was captured. Check that the microphone is on, then answer again.")]
    NoAnswerCaptured,
    #[error("Not supported on this platform: {0}")]
    Unsupported(String),
    #[error("Cancelled.")]
    Cancelled,
}

// ============================================================================
// Platform traits (implemented in proctal-platform; faked in core tests)
// ============================================================================

#[async_trait]
pub trait AudioSourceFactory: Send + Sync {
    fn list_devices(&self, speaker: Speaker) -> Result<Vec<AudioDevice>>;
    /// `device: None` = system default. Stream ends on device loss after yielding nothing
    /// further; the opener reports loss via `Err` from `open` or by ending the stream.
    /// Dropping the stream must stop capture and release OS resources.
    async fn open(
        &self,
        speaker: Speaker,
        device: Option<String>,
    ) -> Result<BoxStream<'static, AudioFrame>>;
}

pub trait SecretStore: Send + Sync {
    fn get(&self, account: &str) -> Result<Option<String>>;
    /// `None` deletes.
    fn set(&self, account: &str, value: Option<&str>) -> Result<()>;
}

#[async_trait]
pub trait ScreenCapture: Send + Sync {
    async fn capture_display_under_pointer(&self) -> Result<Attachment>;
}

pub trait Permissions: Send + Sync {
    fn status(&self, p: Permission) -> PermissionStatus;
    /// Triggers the OS prompt or opens the right settings pane.
    fn request(&self, p: Permission);
}

pub trait Appearance: Send + Sync {
    /// macOS: NSWorkspace.accessibilityDisplayShouldReduceTransparency;
    /// Windows: transparency effects off.
    fn reduce_transparency(&self) -> bool;
}

// ============================================================================
// Provider traits (implemented in proctal-core::providers)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: Role,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct AnswerRequest {
    pub model: String,
    pub reasoning: Reasoning,
    pub instructions: String,
    pub messages: Vec<ChatMessage>,
    /// Attached to the last user message.
    pub images: Vec<Attachment>,
    /// Structured output (practice scoring). `None` = free text.
    pub json_schema: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct Usage {
    pub input_tokens: u32,
    pub output_tokens: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AnswerEvent {
    Delta(String),
    Done {
        usage: Option<Usage>,
        tier: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum TranscriptionEvent {
    Partial { item_id: String, text: String },
    Final { item_id: String, text: String },
    Reconnecting { attempt: u32 },
    Error(ProctalError),
}

pub trait AnswerProvider: Send + Sync {
    fn stream(
        &self,
        req: AnswerRequest,
        cancel: CancellationToken,
    ) -> BoxStream<'static, Result<AnswerEvent>>;
}

pub trait TranscriptionProvider: Send + Sync {
    /// Owns reconnect, session rotation and the final flush on cancel.
    fn run(
        &self,
        speaker: Speaker,
        hints: Vec<String>,
        audio: BoxStream<'static, AudioFrame>,
        cancel: CancellationToken,
    ) -> BoxStream<'static, TranscriptionEvent>;
}

/// Builds providers from current preferences; the real one reads the API key from
/// `SecretStore` at call time, so key/endpoint changes apply on the next session.
pub trait ProviderFactory: Send + Sync {
    fn answer(&self, prefs: &AppPreferences) -> Result<Arc<dyn AnswerProvider>>;
    fn transcription(&self, prefs: &AppPreferences) -> Result<Arc<dyn TranscriptionProvider>>;
}

// ============================================================================
// Practice and history
// ============================================================================

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PracticeQuestion {
    /// 1-based (1..=total); the UI displays it as-is.
    pub index: u8,
    pub total: u8,
    pub text: String,
    /// e.g. "Behavioural", "System design", "Coding".
    pub category: String,
    /// `Some(i)`: a follow-up to question `i`, generated from the candidate's answer.
    #[serde(default)]
    pub follow_up_of: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RubricScore {
    pub criterion: String,
    /// 1..=5.
    pub score: u8,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PracticeFeedback {
    pub question_index: u8,
    pub scores: Vec<RubricScore>,
    pub worked: Vec<String>,
    pub improve: Vec<String>,
    pub model_answer: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum HistoryKind {
    Answer,
    Practice,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct HistoryEntry {
    pub id: Uuid,
    #[ts(type = "number")]
    pub at_ms: i64,
    pub kind: HistoryKind,
    pub question: String,
    pub answer: String,
    pub feedback: Option<PracticeFeedback>,
}

/// Append-only (JSON Lines). Called only when `save_history` is on.
pub trait HistorySink: Send + Sync {
    fn append(&self, entry: &HistoryEntry) -> Result<()>;
}

// ============================================================================
// Engine API (implemented by A1 as `proctal_core::engine::Engine`)
//
//   impl Engine {
//       pub fn new(deps: EngineDeps) -> (Engine, EngineOutputs);  // spawns its actor on the
//                                                                 // current tokio runtime
//       pub fn perform(&self, action: UserAction);               // non-blocking, never panics
//       pub fn shutdown(&self);                                  // cancels the token tree
//   }
// ============================================================================

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
#[serde(tag = "kind")]
pub enum AnswerChunk {
    Start {
        #[ts(type = "number")]
        answer_id: u64,
        question: String,
    },
    /// Coalesced by the engine every 30 ms.
    Delta {
        #[ts(type = "number")]
        answer_id: u64,
        text: String,
    },
    Done {
        #[ts(type = "number")]
        answer_id: u64,
        usage: Option<Usage>,
        tier: Option<String>,
    },
    Failed {
        #[ts(type = "number")]
        answer_id: u64,
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
#[serde(tag = "kind")]
pub enum PracticeEvent {
    Question(PracticeQuestion),
    /// Seconds remaining in "your turn".
    Timer {
        remaining_s: u16,
    },
    Feedback(PracticeFeedback),
    Finished,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
#[serde(tag = "kind", content = "data")]
pub enum EngineEvent {
    Caption(CaptionTurn),
    Answer(AnswerChunk),
    Practice(PracticeEvent),
    Images(Vec<AttachmentThumb>),
    /// Likely interviewer follow-ups for a finished answer (when `suggest_follow_ups`).
    Suggestions {
        #[ts(type = "number")]
        answer_id: u64,
        items: Vec<String>,
    },
    /// Transcription for `speaker` is reconnecting; cleared by the next Caption for it.
    Reconnecting {
        speaker: Speaker,
        attempt: u32,
    },
    /// Text for the clipboard (CopyAnswer); src-tauri writes it.
    Clipboard(String),
    Error(ProctalError),
}

pub struct EngineDeps {
    pub audio: Arc<dyn AudioSourceFactory>,
    pub providers: Arc<dyn ProviderFactory>,
    pub history: Arc<dyn HistorySink>,
    pub prefs: watch::Receiver<AppPreferences>,
    pub documents: watch::Receiver<Vec<ContextDocument>>,
}

pub struct EngineOutputs {
    pub phase: watch::Receiver<SessionPhase>,
    pub levels: watch::Receiver<Levels>,
    pub events: mpsc::Receiver<EngineEvent>,
}
