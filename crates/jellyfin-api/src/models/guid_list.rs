use crate::Guid;
use serde::{Deserialize, Serialize};

/// A JSON array of GUID strings (always present, possibly empty).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct GuidList(pub Vec<Guid>);
