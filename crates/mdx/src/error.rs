use std::fmt;

#[derive(Debug)]
pub enum MdxError {
    Io(std::io::Error),
    InvalidFormat(String),
    Unsupported(String),
    CrcMismatch { expected: u32, actual: u32 },
    Decompression(String),
    Link(String),
    OutOfRange(String),
}

impl fmt::Display for MdxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MdxError::Io(e) => write!(f, "I/O error: {e}"),
            MdxError::InvalidFormat(msg) => write!(f, "Invalid MDX/MDD format: {msg}"),
            MdxError::Unsupported(msg) => write!(f, "Unsupported MDX/MDD feature: {msg}"),
            MdxError::CrcMismatch { expected, actual } => {
                write!(f, "Checksum mismatch: expected {expected:#010x}, got {actual:#010x}")
            }
            MdxError::Decompression(msg) => write!(f, "Decompression failed: {msg}"),
            MdxError::Link(msg) => write!(f, "Link resolution failed: {msg}"),
            MdxError::OutOfRange(msg) => write!(f, "Out of range: {msg}"),
        }
    }
}

impl std::error::Error for MdxError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            MdxError::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for MdxError {
    fn from(err: std::io::Error) -> Self {
        MdxError::Io(err)
    }
}

pub type Result<T> = std::result::Result<T, MdxError>;
