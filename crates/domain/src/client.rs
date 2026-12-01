//! Connection metadata captured when a socket is upgraded.

use serde::Serialize;

/// Where a socket connection came from, as far as the server can tell.
///
/// Everything here is best-effort: the address comes from the proxy headers
/// when a CDN sits in front of us, and the geo fields exist only when that CDN
/// sends them. Nothing is looked up externally.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ClientInfo {
    /// Client address: `X-Forwarded-For` first, then the socket peer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ip: Option<String>,
    /// ISO country code reported by the CDN, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    /// Region reported by the CDN, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    /// City reported by the CDN, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub city: Option<String>,
    /// Raw `User-Agent`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
    /// Preferred language from `Accept-Language`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// When the socket was accepted, RFC 3339 in UTC.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connected_at: Option<String>,
}

/// Headers that carry the client address, most specific first.
const IP_HEADERS: [&str; 4] = [
    "cf-connecting-ip",
    "true-client-ip",
    "x-real-ip",
    "x-forwarded-for",
];
/// Headers that carry the client country.
const COUNTRY_HEADERS: [&str; 4] = [
    "cf-ipcountry",
    "x-vercel-ip-country",
    "x-country-code",
    "x-geo-country",
];
/// Headers that carry the client region.
const REGION_HEADERS: [&str; 3] = ["x-vercel-ip-country-region", "cf-region", "x-geo-region"];
/// Headers that carry the client city.
const CITY_HEADERS: [&str; 3] = ["cf-ipcity", "x-vercel-ip-city", "x-geo-city"];

impl ClientInfo {
    /// Build the record from request headers plus the socket peer address.
    ///
    /// Header names are matched case-insensitively, so callers can pass the
    /// raw pairs straight from the request.
    pub fn from_headers(
        headers: impl IntoIterator<Item = (String, String)>,
        peer_ip: Option<String>,
    ) -> Self {
        let mut pairs: Vec<(String, String)> = headers
            .into_iter()
            .map(|(name, value)| (name.to_ascii_lowercase(), value))
            .collect();
        pairs.sort_by(|a, b| a.0.cmp(&b.0));

        let lookup = |names: &[&str]| -> Option<String> {
            names.iter().find_map(|name| {
                pairs
                    .iter()
                    .find(|(key, _)| key == name)
                    .map(|(_, value)| value.trim())
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
            })
        };

        let ip = lookup(&IP_HEADERS)
            .and_then(|value| {
                value
                    .split(',')
                    .next()
                    .map(|first| first.trim().to_string())
            })
            .filter(|value| !value.is_empty())
            .or(peer_ip);

        Self {
            ip,
            country: lookup(&COUNTRY_HEADERS).map(|value| value.to_uppercase()),
            region: lookup(&REGION_HEADERS),
            city: lookup(&CITY_HEADERS),
            user_agent: lookup(&["user-agent"]),
            language: lookup(&["accept-language"])
                .and_then(|value| value.split(',').next().map(|tag| tag.trim().to_string())),
            connected_at: Some(chrono::Utc::now().to_rfc3339()),
        }
    }

    /// True when nothing but the timestamp is known.
    pub fn is_empty(&self) -> bool {
        self.ip.is_none()
            && self.country.is_none()
            && self.region.is_none()
            && self.city.is_none()
            && self.user_agent.is_none()
            && self.language.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(items: &[(&str, &str)]) -> Vec<(String, String)> {
        items
            .iter()
            .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
            .collect()
    }

    #[test]
    fn forwarded_for_wins_over_the_peer_address() {
        let info = ClientInfo::from_headers(
            pairs(&[("X-Forwarded-For", "203.0.113.7, 10.0.0.1")]),
            Some("10.0.0.1".into()),
        );
        assert_eq!(info.ip.as_deref(), Some("203.0.113.7"));
    }

    #[test]
    fn cdn_headers_beat_forwarded_for() {
        let info = ClientInfo::from_headers(
            pairs(&[
                ("X-Forwarded-For", "10.0.0.1"),
                ("CF-Connecting-IP", "198.51.100.4"),
            ]),
            None,
        );
        assert_eq!(info.ip.as_deref(), Some("198.51.100.4"));
    }

    #[test]
    fn geo_headers_are_normalised() {
        let info = ClientInfo::from_headers(
            pairs(&[
                ("cf-ipcountry", "de"),
                ("x-vercel-ip-city", "Berlin"),
                ("Accept-Language", "de-DE,de;q=0.9,en;q=0.8"),
            ]),
            None,
        );
        assert_eq!(info.country.as_deref(), Some("DE"));
        assert_eq!(info.city.as_deref(), Some("Berlin"));
        assert_eq!(info.language.as_deref(), Some("de-DE"));
        assert!(info.connected_at.is_some());
    }

    #[test]
    fn missing_headers_leave_only_the_timestamp() {
        let info = ClientInfo::from_headers(Vec::new(), None);
        assert!(info.is_empty());
        assert!(info.connected_at.is_some());
    }

    #[test]
    fn blank_values_are_ignored() {
        let info = ClientInfo::from_headers(
            pairs(&[("X-Real-IP", "   "), ("User-Agent", "curl/8.0")]),
            Some("127.0.0.1".into()),
        );
        assert_eq!(info.ip.as_deref(), Some("127.0.0.1"));
        assert_eq!(info.user_agent.as_deref(), Some("curl/8.0"));
    }
}
