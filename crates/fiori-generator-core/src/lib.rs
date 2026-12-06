pub mod builder;
pub mod catalog;
pub mod codegen;
pub mod gemini;
pub mod inspector;
pub mod packer;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum GeneratorError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("CSDL/EDMX error: {0}")]
    Csdl(#[from] odata_csdl::CsdlError),
    #[error("SAPUI5 ingestion error: {0}")]
    Ingest(#[from] ui5_ingest::Ui5IngestError),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("missing required artifact: {0}")]
    MissingArtifact(String),
    #[error("Gemini LLM error: {0}")]
    Llm(String),
    #[error("build failed: {0}")]
    BuildFailed(String),
}
