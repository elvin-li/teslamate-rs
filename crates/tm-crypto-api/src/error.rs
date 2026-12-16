use thiserror::Error;

#[derive(Debug, Error)]
pub enum ApiError {
    #[error("vault error: {0}")]
    Vault(String),

    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("not signed in / unauthorized")]
    Unauthorized,

    #[error("vehicle unavailable (asleep or offline)")]
    VehicleUnavailable,

    #[error("vehicle not found")]
    VehicleNotFound,

    #[error("vehicle in service")]
    VehicleInService,

    #[error("rate limited; retry after {0}s")]
    TooManyRequests(u64),

    #[error("oauth refresh failed: {0}")]
    OAuth(String),

    #[error("streaming error: {0}")]
    Streaming(String),

    #[error("unexpected api response ({status}): {body}")]
    Unexpected { status: u16, body: String },
}

pub type Result<T> = std::result::Result<T, ApiError>;
