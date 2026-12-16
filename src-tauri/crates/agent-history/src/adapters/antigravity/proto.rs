//! Responsibilities: declare the native protobuf fields that the adapter reads.
//! Not responsible for: generating schemas or replacing the complete retained wire evidence.

use prost::Message;

#[derive(Message, Clone)]
pub struct Timestamp {
    #[prost(int64, tag = "1")]
    pub seconds: i64,
    #[prost(int32, tag = "2")]
    pub nanos: i32,
}
impl Timestamp {
    pub fn millis(&self) -> Option<i64> {
        self.seconds.checked_mul(1000)?.checked_add(i64::from(self.nanos) / 1_000_000)
    }
}

#[derive(Message, Clone)]
pub struct Workspace {
    #[prost(string, tag = "1")]
    pub uri: String,
}
#[derive(Message, Clone)]
pub struct TrajectoryMetadata {
    #[prost(message, repeated, tag = "1")]
    pub workspaces: Vec<Workspace>,
    #[prost(message, optional, tag = "2")]
    pub created: Option<Timestamp>,
    #[prost(string, tag = "5")]
    pub parent: String,
    #[prost(string, repeated, tag = "7")]
    pub workspace_uris: Vec<String>,
}
#[derive(Message, Clone)]
pub struct TrajectoryReference {
    #[prost(int32, tag = "5")]
    pub kind: i32,
    #[prost(string, tag = "6")]
    pub conversation: String,
}
#[derive(Message, Clone)]
pub struct Summary {
    #[prost(string, tag = "1")]
    pub title: String,
    #[prost(uint32, tag = "2")]
    pub steps: u32,
    #[prost(message, optional, tag = "3")]
    pub updated: Option<Timestamp>,
    #[prost(message, optional, tag = "7")]
    pub created: Option<Timestamp>,
    #[prost(message, repeated, tag = "9")]
    pub workspaces: Vec<Workspace>,
    #[prost(message, optional, tag = "15")]
    pub annotations: Option<Annotations>,
    #[prost(message, optional, tag = "17")]
    pub trajectory: Option<TrajectoryMetadata>,
    #[prost(int32, tag = "20")]
    pub source: i32,
    #[prost(string, tag = "24")]
    pub fork_parent: String,
}
#[derive(Message, Clone)]
pub struct Annotations {
    #[prost(string, tag = "1")]
    pub title: String,
}

#[derive(Message, Clone)]
pub struct Step {
    #[prost(int32, tag = "1")]
    pub kind: i32,
    #[prost(int32, tag = "4")]
    pub status: i32,
    #[prost(message, optional, tag = "5")]
    pub metadata: Option<StepMetadata>,
    #[prost(message, optional, tag = "19")]
    pub user: Option<UserInput>,
    #[prost(message, optional, tag = "20")]
    pub response: Option<Response>,
    #[prost(message, optional, tag = "140")]
    pub generic: Option<Generic>,
    #[prost(message, optional, tag = "30")]
    pub checkpoint: Option<Checkpoint>,
    #[prost(message, optional, tag = "24")]
    pub error_message: Option<ErrorMessage>,
    #[prost(message, optional, tag = "31")]
    pub error: Option<ErrorDetails>,
    #[prost(message, optional, tag = "111")]
    pub history: Option<Text>,
    #[prost(message, optional, tag = "114")]
    pub system: Option<SystemMessage>,
    #[prost(message, optional, tag = "103")]
    pub ephemeral: Option<Ephemeral>,
    #[prost(message, optional, tag = "14")]
    pub view: Option<ViewFile>,
    #[prost(message, optional, tag = "28")]
    pub command: Option<RunCommand>,
    #[prost(message, optional, tag = "10")]
    pub edit: Option<CodeAction>,
    #[prost(message, optional, tag = "15")]
    pub list: Option<Directory>,
    #[prost(message, optional, tag = "13")]
    pub grep: Option<Grep>,
    #[prost(message, optional, tag = "42")]
    pub web: Option<WebSearch>,
    #[prost(message, optional, tag = "40")]
    pub url: Option<ReadUrl>,
    #[prost(message, optional, tag = "154")]
    pub ask: Option<Ask>,
}
#[derive(Message, Clone)]
pub struct StepMetadata {
    #[prost(message, optional, tag = "1")]
    pub created: Option<Timestamp>,
    #[prost(int32, tag = "3")]
    pub source: i32,
    #[prost(message, optional, tag = "4")]
    pub call: Option<Call>,
    #[prost(message, optional, tag = "9")]
    pub usage: Option<Usage>,
    #[prost(int32, tag = "11")]
    pub model: i32,
    #[prost(string, tag = "30")]
    pub tool_summary: String,
    #[prost(message, optional, tag = "24")]
    pub model_info: Option<ModelInfo>,
}
#[derive(Message, Clone)]
pub struct Usage {
    #[prost(int32, tag = "1")]
    pub model: i32,
    #[prost(uint64, tag = "2")]
    pub input: u64,
    #[prost(uint64, tag = "3")]
    pub output: u64,
    #[prost(uint64, tag = "4")]
    pub cache_write: u64,
    #[prost(uint64, tag = "5")]
    pub cache_read: u64,
}
#[derive(Message, Clone)]
pub struct Call {
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(string, tag = "2")]
    pub name: String,
    #[prost(string, tag = "3")]
    pub arguments: String,
}
#[derive(Message, Clone)]
pub struct Media {
    #[prost(string, tag = "1")]
    pub mime: String,
    #[prost(bytes = "vec", tag = "2")]
    pub data: Vec<u8>,
    #[prost(string, tag = "5")]
    pub uri: String,
}
#[derive(Message, Clone)]
pub struct Image {
    #[prost(string, tag = "1")]
    pub data: String,
    #[prost(string, tag = "2")]
    pub mime: String,
    #[prost(string, tag = "4")]
    pub uri: String,
}
#[derive(Message, Clone)]
pub struct Text {
    #[prost(string, tag = "1")]
    pub text: String,
}
#[derive(Message, Clone)]
pub struct UserInput {
    #[prost(string, tag = "1")]
    pub query: String,
    #[prost(string, tag = "2")]
    pub response: String,
    #[prost(message, repeated, tag = "3")]
    pub items: Vec<Text>,
    #[prost(message, repeated, tag = "5")]
    pub images: Vec<Image>,
    #[prost(message, repeated, tag = "7")]
    pub comments: Vec<ArtifactComment>,
    #[prost(message, repeated, tag = "9")]
    pub media: Vec<Media>,
    #[prost(string, tag = "19")]
    pub id: String,
}
#[derive(Message, Clone)]
pub struct Response {
    #[prost(string, tag = "1")]
    pub text: String,
    #[prost(string, tag = "3")]
    pub thinking: String,
    #[prost(string, tag = "6")]
    pub id: String,
    #[prost(message, repeated, tag = "7")]
    pub calls: Vec<Call>,
    #[prost(string, tag = "8")]
    pub modified: String,
    #[prost(message, repeated, tag = "20")]
    pub media: Vec<Media>,
}
#[derive(Message, Clone)]
pub struct Checkpoint {
    #[prost(string, tag = "4")]
    pub intent: String,
    #[prost(string, tag = "5")]
    pub summary: String,
    #[prost(uint32, tag = "11")]
    pub start: u32,
    #[prost(uint32, tag = "12")]
    pub end: u32,
    #[prost(message, repeated, tag = "14")]
    pub artifacts: Vec<ArtifactSnapshot>,
}
#[derive(Message, Clone)]
pub struct ArtifactSnapshot {
    #[prost(string, tag = "3")]
    pub uri: String,
}
#[derive(Message, Clone)]
pub struct Generic {
    #[prost(message, optional, tag = "2")]
    pub result: Option<GenericResult>,
}
#[derive(Message, Clone)]
pub struct GenericResult {
    #[prost(message, optional, tag = "10")]
    pub(super) object: Option<super::tool_value::Object>,
    #[prost(message, optional, tag = "11")]
    pub(super) value: Option<super::tool_value::NativeValue>,
    #[prost(string, tag = "1")]
    pub text: String,
    #[prost(message, repeated, tag = "4")]
    pub media: Vec<Media>,
    #[prost(string, tag = "7")]
    pub output_uri: String,
}
#[derive(Message, Clone)]
pub struct ErrorMessage {
    #[prost(message, optional, tag = "3")]
    pub error: Option<ErrorDetails>,
}
#[derive(Message, Clone)]
pub struct ErrorDetails {
    #[prost(string, tag = "1")]
    pub user: String,
    #[prost(string, tag = "2")]
    pub short: String,
    #[prost(string, tag = "3")]
    pub full: String,
}
#[derive(Message, Clone)]
pub struct Ephemeral {
    #[prost(string, tag = "1")]
    pub text: String,
    #[prost(message, repeated, tag = "2")]
    pub media: Vec<Media>,
    #[prost(message, repeated, tag = "4")]
    pub attachments: Vec<Media>,
}
#[derive(Message, Clone)]
pub struct ViewFile {
    #[prost(string, tag = "4")]
    pub content: String,
    #[prost(message, optional, tag = "14")]
    pub image: Option<Image>,
    #[prost(message, optional, tag = "15")]
    pub media: Option<Media>,
}
#[derive(Message, Clone)]
pub struct RunCommand {
    #[prost(string, tag = "4")]
    pub stdout: String,
    #[prost(string, tag = "5")]
    pub stderr: String,
    #[prost(message, optional, tag = "21")]
    pub combined: Option<CommandOutput>,
}
#[derive(Message, Clone)]
pub struct CommandOutput {
    #[prost(string, tag = "1")]
    pub full: String,
    #[prost(string, tag = "2")]
    pub truncated: String,
}
#[derive(Message, Clone)]
pub struct CodeAction {
    #[prost(string, tag = "26")]
    pub description: String,
}
#[derive(Message, Clone)]
pub struct Directory {
    #[prost(string, repeated, tag = "2")]
    pub children: Vec<String>,
    #[prost(message, repeated, tag = "3")]
    pub entries: Vec<DirectoryEntry>,
}
#[derive(Message, Clone)]
pub struct Grep {
    #[prost(string, tag = "3")]
    pub output: String,
    #[prost(message, repeated, tag = "4")]
    pub matches: Vec<GrepMatch>,
}
#[derive(Message, Clone)]
pub struct GrepMatch {
    #[prost(string, tag = "3")]
    pub content: String,
}
#[derive(Message, Clone)]
pub struct WebSearch {
    #[prost(message, repeated, tag = "2")]
    pub documents: Vec<Document>,
    #[prost(string, tag = "5")]
    pub summary: String,
}
#[derive(Message, Clone)]
pub struct ReadUrl {
    #[prost(message, optional, tag = "2")]
    pub document: Option<Document>,
    #[prost(string, tag = "6")]
    pub content_path: String,
}
#[derive(Message, Clone)]
pub struct Ask {
    #[prost(message, repeated, tag = "1")]
    pub questions: Vec<Text>,
}
#[derive(Message, Clone)]
pub struct DirectoryEntry {
    #[prost(string, tag = "1")]
    pub name: String,
}
#[derive(Message, Clone)]
pub struct ArtifactComment {
    #[prost(string, tag = "1")]
    pub uri: String,
    #[prost(string, tag = "4")]
    pub comment: String,
}

#[derive(Message, Clone)]
pub struct SystemMessage {
    #[prost(string, tag = "1")]
    pub text: String,
    #[prost(message, repeated, tag = "6")]
    pub media: Vec<Media>,
}
#[derive(Message, Clone)]
pub struct ModelInfo {
    #[prost(string, tag = "8")]
    pub name: String,
}

#[derive(Message, Clone)]
pub struct Document {
    #[prost(string, tag = "2")]
    pub text: String,
    #[prost(message, repeated, tag = "6")]
    pub chunks: Vec<Text>,
    #[prost(string, tag = "7")]
    pub summary: String,
    #[prost(message, optional, tag = "8")]
    pub image: Option<Image>,
    #[prost(message, optional, tag = "10")]
    pub media: Option<Media>,
}

#[derive(Message, Clone)]
pub struct SummaryEntry {
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(message, optional, tag = "2")]
    pub summary: Option<Summary>,
}
