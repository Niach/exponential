//! #VAPP-356 `exponential://app/<id>[?appScreen=<name>&appParams=<json>]`: an
//! app's own notification opens the app on its screen (the phones' push link,
//! inbox-route.json `pushAppKeys`). eDE's shell inbox builds it, the IDE reads
//! it.

use std::collections::BTreeMap;

use crate::encode::{percent_decode, percent_encode};
use crate::login::OAUTH_CALLBACK_SCHEME;

const SCREEN: &str = "appScreen";
const PARAMS: &str = "appParams";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppDeepLink {
    pub app_id: String,
    /// `None` = the app's home.
    pub screen: Option<String>,
    pub params: BTreeMap<String, String>,
}

impl AppDeepLink {
    pub fn url(&self) -> String {
        let base = format!("{OAUTH_CALLBACK_SCHEME}://app/{}", self.app_id);
        let Some(screen) = &self.screen else { return base };
        let params = serde_json::to_string(&self.params).unwrap_or_default();
        format!("{base}?{SCREEN}={}&{PARAMS}={}", percent_encode(screen), percent_encode(&params))
    }

    pub fn parse(url: &str) -> Option<Self> {
        let rest = url.strip_prefix(&format!("{OAUTH_CALLBACK_SCHEME}://app/"))?.split('#').next()?;
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let app_id = path.trim_end_matches('/');
        if app_id.is_empty() {
            return None;
        }
        let param = |key: &str| {
            query.split('&').find_map(|pair| pair.strip_prefix(key)?.strip_prefix('=')).filter(|value| !value.is_empty()).map(percent_decode)
        };
        Some(Self {
            app_id: app_id.to_string(),
            screen: param(SCREEN),
            params: param(PARAMS).and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_reads_back() {
        let link = AppDeepLink {
            app_id: "app-1".into(),
            screen: Some("today".into()),
            params: [("habit".to_string(), "a & b=ü".to_string())].into(),
        };
        assert_eq!(AppDeepLink::parse(&link.url()), Some(link));
        let home = AppDeepLink { app_id: "app-1".into(), screen: None, params: BTreeMap::new() };
        assert_eq!(home.url(), "exponential://app/app-1");
        assert_eq!(AppDeepLink::parse(&home.url()), Some(home));
    }

    #[test]
    fn malformed_params_are_dropped_and_other_links_are_none() {
        let link = AppDeepLink::parse("exponential://app/app-1?appScreen=today&appParams=%7B").unwrap();
        assert_eq!((link.screen.as_deref(), link.params.len()), (Some("today"), 0));
        assert_eq!(AppDeepLink::parse("exponential://app/"), None);
        assert_eq!(AppDeepLink::parse("exponential://issue/EXP-1"), None);
    }
}
