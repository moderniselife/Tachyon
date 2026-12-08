use serde::{Deserialize, Serialize};

/// What Kotlin-SDK based clients (Findroid, Jellyfin Android TV) require in
/// `PublicSystemInfo.ProductName`; any other value scores the server as BAD.
pub const COMPAT_PRODUCT_NAME: &str = "Jellyfin Server";

/// `GET /System/Info/Public` (anonymous). Every field is nullable in the spec, but
/// clients use `Id` as the server identity, `Version` for feature gating and
/// `ProductName` for the check above.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct PublicSystemInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_address: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub product_name: Option<String>,
    /// Obsolete; real servers send an empty string.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operating_system: Option<String>,
    /// 32 hex characters, stable across restarts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub startup_wizard_completed: Option<bool>,
}

impl PublicSystemInfo {
    pub fn new(server_name: &str, version: &str, id: &str, local_address: &str) -> Self {
        Self {
            local_address: Some(local_address.into()),
            server_name: Some(server_name.into()),
            version: Some(version.into()),
            product_name: Some(COMPAT_PRODUCT_NAME.into()),
            operating_system: Some(String::new()),
            id: Some(id.into()),
            startup_wizard_completed: Some(true),
        }
    }
}

/// `GET /Branding/Configuration` (anonymous). Web and Android TV call it on the login screen.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct BrandingOptionsDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub login_disclaimer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_css: Option<String>,
    pub splashscreen_enabled: bool,
}
