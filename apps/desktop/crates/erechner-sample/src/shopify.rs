//! A recorded Shopify for the `net` port (the Engine's builtin [`NetPort`]
//! over this [`HttpTransport`]): `GET /admin/api/2024-10/shop.json`
//! answers the recorded shop for the shops it knows, 404 otherwise.

use std::sync::Mutex;

use eengine::ports::builtin::{HttpResponse, HttpTransport};
use eengine::ports::PortError;

pub struct RecordedShopify {
    shops: Vec<(String, String)>,
    pub requests: Mutex<Vec<String>>,
}

impl RecordedShopify {
    /// `(shop, name)` pairs it answers.
    pub fn new(shops: &[(&str, &str)]) -> Self {
        RecordedShopify { shops: shops.iter().map(|(s, n)| (s.to_string(), n.to_string())).collect(), requests: Mutex::new(Vec::new()) }
    }
}

impl HttpTransport for RecordedShopify {
    fn request(&self, method: &str, url: &str, _headers: &[(String, String)], _body: Option<&[u8]>) -> Result<HttpResponse, PortError> {
        self.requests.lock().unwrap().push(format!("{method} {url}"));
        let hit = self.shops.iter().find(|(s, _)| url == format!("https://{s}.myshopify.com/admin/api/2024-10/shop.json"));
        Ok(match hit {
            Some((shop, name)) => HttpResponse {
                status: 200,
                headers: vec![("content-type".into(), "application/json".into())],
                body: format!("{{\"shop\":{{\"name\":\"{name}\",\"myshopify_domain\":\"{shop}.myshopify.com\"}}}}").into_bytes(),
            },
            None => HttpResponse { status: 404, headers: Vec::new(), body: b"{\"errors\":\"Not Found\"}".to_vec() },
        })
    }
}
