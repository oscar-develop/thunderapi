//! Authentication added to a request ready to go out.
//!
//! The fields come from the collection already with their variables replaced. Basic, Bearer,
//! API key, WSSE, AWS Signature v4 and OAuth 1.0 are added before sending; Digest answers the
//! server's challenge (a first request without it, then the right one); OAuth 2.0 gets its token
//! in [`crate::oauth2`].

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest as _, Sha256};
use thunderapi_collection::Auth;
use url::Url;

use crate::http::{OutBody, Outgoing};

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    #[error("{0} authentication is not supported yet")]
    Unsupported(String),
    #[error("{0}")]
    Invalid(String),
}

/// What is left to do after sending, depending on the mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Followup {
    None,
    /// Answer a `401` with a Digest challenge using these credentials.
    Digest {
        username: String,
        password: String,
    },
}

/// Adds the authentication that doesn't need the server. OAuth 2.0 tokens are added by the
/// caller before (see `oauth2::apply`).
pub fn apply(auth: &Auth, out: &mut Outgoing) -> Result<Followup, AuthError> {
    let Auth::Mode(_) = auth else {
        return Ok(Followup::None);
    };
    let f = |path: &str| auth.field(path);
    match auth.kind().as_str() {
        "basic" => {
            let token = B64.encode(format!("{}:{}", f("username"), f("password")));
            out.set_header("Authorization", format!("Basic {token}"));
        }
        "bearer" => {
            out.set_header("Authorization", format!("Bearer {}", f("token")));
        }
        "apikey" => {
            let key = f("key");
            if key.is_empty() {
                return Ok(Followup::None);
            }
            if f("placement") == "query" {
                out.url = add_query(&out.url, &key, &f("value"));
            } else {
                out.set_header(&key, f("value"));
            }
        }
        "digest" => {
            return Ok(Followup::Digest {
                username: f("username"),
                password: f("password"),
            });
        }
        "wsse" => {
            let nonce = uuid::Uuid::new_v4().simple().to_string();
            let created = jiff::Timestamp::now().to_string();
            let mut sha = sha1::Sha1::new();
            sha.update(nonce.as_bytes());
            sha.update(created.as_bytes());
            sha.update(f("password").as_bytes());
            let digest = B64.encode(sha.finalize());
            out.set_header("Authorization", "WSSE profile=\"UsernameToken\"");
            out.set_header(
                "X-WSSE",
                format!(
                    "UsernameToken Username=\"{}\", PasswordDigest=\"{digest}\", Nonce=\"{}\", Created=\"{created}\"",
                    f("username"),
                    B64.encode(nonce.as_bytes())
                ),
            );
        }
        "awsv4" => aws_v4(auth, out, jiff::Timestamp::now())?,
        "oauth1" => oauth1(auth, out)?,
        "oauth2" => {}
        "ntlm" => return Err(AuthError::Unsupported("NTLM".into())),
        "akamai-edgegrid" => return Err(AuthError::Unsupported("Akamai EdgeGrid".into())),
        other => return Err(AuthError::Unsupported(other.to_owned())),
    }
    Ok(Followup::None)
}

pub fn add_query(url: &str, key: &str, value: &str) -> String {
    match Url::parse(url) {
        Ok(mut u) => {
            u.query_pairs_mut().append_pair(key, value);
            u.to_string()
        }
        Err(_) => {
            let sep = if url.contains('?') { '&' } else { '?' };
            format!("{url}{sep}{}={}", encode(key), encode(value))
        }
    }
}

/// RFC 3986: only the unreserved characters stay as they are.
pub fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hmac256(key: &[u8], data: &[u8]) -> Vec<u8> {
    // HMAC takes keys of any length: the error never happens.
    let Ok(mut mac) = <Hmac<Sha256> as KeyInit>::new_from_slice(key) else {
        return Vec::new();
    };
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

// ---------------------------------------------------------------- Digest

/// The `Authorization` that answers a Digest challenge (`WWW-Authenticate: Digest …`).
pub fn digest_answer(
    challenge: &str,
    method: &str,
    url: &str,
    username: &str,
    password: &str,
    cnonce: &str,
) -> Option<String> {
    let rest = challenge
        .trim()
        .strip_prefix("Digest")
        .or_else(|| challenge.trim().strip_prefix("digest"))?;
    let params = parse_params(rest);
    let get = |k: &str| {
        params
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(k))
            .map(|(_, v)| v.clone())
    };
    let realm = get("realm").unwrap_or_default();
    let nonce = get("nonce")?;
    let algorithm = get("algorithm").unwrap_or_else(|| "MD5".into());
    let qop = get("qop").map(|q| {
        if q.split(',').any(|x| x.trim() == "auth") {
            "auth".to_owned()
        } else {
            q.split(',').next().unwrap_or("auth").trim().to_owned()
        }
    });
    let hash = |s: &str| -> String {
        if algorithm.to_uppercase().starts_with("SHA-256") {
            hex(&Sha256::digest(s.as_bytes()))
        } else {
            hex(&md5::Md5::digest(s.as_bytes()))
        }
    };
    let parsed = Url::parse(url).ok()?;
    let uri = match parsed.query() {
        Some(q) => format!("{}?{q}", parsed.path()),
        None => parsed.path().to_owned(),
    };
    let mut ha1 = hash(&format!("{username}:{realm}:{password}"));
    if algorithm.to_lowercase().ends_with("-sess") {
        ha1 = hash(&format!("{ha1}:{nonce}:{cnonce}"));
    }
    let ha2 = hash(&format!("{}:{uri}", method.to_uppercase()));
    let nc = "00000001";
    let response = match &qop {
        Some(q) => hash(&format!("{ha1}:{nonce}:{nc}:{cnonce}:{q}:{ha2}")),
        None => hash(&format!("{ha1}:{nonce}:{ha2}")),
    };
    let mut header = format!(
        "Digest username=\"{username}\", realm=\"{realm}\", nonce=\"{nonce}\", uri=\"{uri}\", algorithm={algorithm}, response=\"{response}\""
    );
    if let Some(q) = qop {
        header.push_str(&format!(", qop={q}, nc={nc}, cnonce=\"{cnonce}\""));
    }
    if let Some(opaque) = get("opaque") {
        header.push_str(&format!(", opaque=\"{opaque}\""));
    }
    Some(header)
}

fn parse_params(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut chars = s.chars().peekable();
    loop {
        while chars.peek().is_some_and(|c| *c == ',' || c.is_whitespace()) {
            chars.next();
        }
        let mut name = String::new();
        while let Some(&c) = chars.peek() {
            if c == '=' {
                break;
            }
            name.push(c);
            chars.next();
        }
        if chars.next().is_none() {
            break;
        }
        let mut value = String::new();
        if chars.peek() == Some(&'"') {
            chars.next();
            while let Some(c) = chars.next() {
                match c {
                    '\\' => {
                        if let Some(n) = chars.next() {
                            value.push(n);
                        }
                    }
                    '"' => break,
                    other => value.push(other),
                }
            }
        } else {
            while let Some(&c) = chars.peek() {
                if c == ',' {
                    break;
                }
                value.push(c);
                chars.next();
            }
        }
        out.push((name.trim().to_owned(), value.trim().to_owned()));
    }
    out
}

// ---------------------------------------------------------------- AWS Signature v4

fn aws_credentials(auth: &Auth) -> Result<(String, String, String), AuthError> {
    let mut key = auth.field("accessKeyId");
    let mut secret = auth.field("secretAccessKey");
    let mut token = auth.field("sessionToken");
    let profile = auth.field("profileName");
    if key.is_empty() && !profile.is_empty() {
        // On WSL the one of Windows can be in the environment too.
        let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        let home = std::env::var_os(home).unwrap_or_default();
        let path = std::path::Path::new(&home).join(".aws").join("credentials");
        let text = std::fs::read_to_string(&path)
            .map_err(|e| AuthError::Invalid(format!("{}: {e}", path.display())))?;
        let mut in_profile = false;
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                in_profile = line.trim_matches(['[', ']']).trim() == profile;
                continue;
            }
            if !in_profile {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                match k.trim() {
                    "aws_access_key_id" => key = v.trim().to_owned(),
                    "aws_secret_access_key" => secret = v.trim().to_owned(),
                    "aws_session_token" => token = v.trim().to_owned(),
                    _ => {}
                }
            }
        }
    }
    if key.is_empty() || secret.is_empty() {
        return Err(AuthError::Invalid(
            "AWS: the access key and the secret are needed".into(),
        ));
    }
    Ok((key, secret, token))
}

fn aws_v4(auth: &Auth, out: &mut Outgoing, now: jiff::Timestamp) -> Result<(), AuthError> {
    let (key, secret, token) = aws_credentials(auth)?;
    let service = auth.field("service");
    let region = auth.field("region");
    if service.is_empty() || region.is_empty() {
        return Err(AuthError::Invalid(
            "AWS: the service and the region are needed".into(),
        ));
    }
    let url = Url::parse(&out.url).map_err(|e| AuthError::Invalid(format!("{}: {e}", out.url)))?;
    let amz_date = now.strftime("%Y%m%dT%H%M%SZ").to_string();
    let date = &amz_date[..8];
    let payload = match &out.body {
        OutBody::Empty => hex(&Sha256::digest(b"")),
        OutBody::Bytes(b) => hex(&Sha256::digest(b)),
        OutBody::Multipart(_) => "UNSIGNED-PAYLOAD".to_owned(),
    };
    let host = match url.port() {
        Some(port) => format!("{}:{port}", url.host_str().unwrap_or_default()),
        None => url.host_str().unwrap_or_default().to_owned(),
    };
    out.set_header("X-Amz-Date", amz_date.clone());
    out.set_header("X-Amz-Content-Sha256", payload.clone());
    if !token.is_empty() {
        out.set_header("X-Amz-Security-Token", token);
    }
    let mut signed: Vec<(String, String)> = vec![("host".into(), host)];
    for (k, v) in &out.headers {
        let lower = k.to_lowercase();
        if lower.starts_with("x-amz-") || lower == "content-type" {
            signed.push((lower, v.split_whitespace().collect::<Vec<_>>().join(" ")));
        }
    }
    signed.sort();
    signed.dedup_by(|a, b| a.0 == b.0);
    let canonical_headers: String = signed.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
    let signed_headers = signed
        .iter()
        .map(|(k, _)| k.as_str())
        .collect::<Vec<_>>()
        .join(";");
    let mut query: Vec<(String, String)> = url
        .query_pairs()
        .map(|(k, v)| (encode(&k), encode(&v)))
        .collect();
    query.sort();
    let canonical_query = query
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&");
    let path = if url.path().is_empty() {
        "/"
    } else {
        url.path()
    };
    let canonical = format!(
        "{}\n{path}\n{canonical_query}\n{canonical_headers}\n{signed_headers}\n{payload}",
        out.method.to_uppercase()
    );
    let scope = format!("{date}/{region}/{service}/aws4_request");
    let to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
        hex(&Sha256::digest(canonical.as_bytes()))
    );
    let k_date = hmac256(format!("AWS4{secret}").as_bytes(), date.as_bytes());
    let k_region = hmac256(&k_date, region.as_bytes());
    let k_service = hmac256(&k_region, service.as_bytes());
    let k_signing = hmac256(&k_service, b"aws4_request");
    let signature = hex(&hmac256(&k_signing, to_sign.as_bytes()));
    out.set_header(
        "Authorization",
        format!(
            "AWS4-HMAC-SHA256 Credential={key}/{scope}, SignedHeaders={signed_headers}, Signature={signature}"
        ),
    );
    Ok(())
}

// ---------------------------------------------------------------- OAuth 1.0

fn oauth1(auth: &Auth, out: &mut Outgoing) -> Result<(), AuthError> {
    let f = |p: &str| auth.field(p);
    let method = {
        let m = f("signatureMethod");
        if m.is_empty() {
            "HMAC-SHA1".to_owned()
        } else {
            m
        }
    };
    if method.starts_with("RSA") {
        return Err(AuthError::Unsupported(format!("OAuth 1.0 with {method}")));
    }
    let nonce = {
        let n = f("nonce");
        if n.is_empty() {
            uuid::Uuid::new_v4().simple().to_string()
        } else {
            n
        }
    };
    let timestamp = {
        let t = f("timestamp");
        if t.is_empty() {
            jiff::Timestamp::now().as_second().to_string()
        } else {
            t
        }
    };
    let version = {
        let v = f("version");
        if v.is_empty() { "1.0".to_owned() } else { v }
    };
    let mut oauth: Vec<(String, String)> = vec![
        ("oauth_consumer_key".into(), f("consumerKey")),
        ("oauth_signature_method".into(), method.clone()),
        ("oauth_timestamp".into(), timestamp),
        ("oauth_nonce".into(), nonce),
        ("oauth_version".into(), version),
    ];
    for (field, name) in [
        ("accessToken", "oauth_token"),
        ("callbackUrl", "oauth_callback"),
        ("verifier", "oauth_verifier"),
    ] {
        let v = f(field);
        if !v.is_empty() {
            oauth.push((name.into(), v));
        }
    }
    if auth.flag("includeBodyHash") == Some(true)
        && let OutBody::Bytes(b) = &out.body
    {
        oauth.push(("oauth_body_hash".into(), B64.encode(sha1::Sha1::digest(b))));
    }
    let url = Url::parse(&out.url).map_err(|e| AuthError::Invalid(format!("{}: {e}", out.url)))?;
    let mut base_url = url.clone();
    base_url.set_query(None);
    base_url.set_fragment(None);
    let mut all: Vec<(String, String)> = oauth.clone();
    all.extend(
        url.query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned())),
    );
    let form = out.header("content-type").is_some_and(|c| {
        c.to_lowercase()
            .starts_with("application/x-www-form-urlencoded")
    });
    if form && let OutBody::Bytes(b) = &out.body {
        all.extend(url::form_urlencoded::parse(b).map(|(k, v)| (k.into_owned(), v.into_owned())));
    }
    let mut encoded: Vec<(String, String)> =
        all.iter().map(|(k, v)| (encode(k), encode(v))).collect();
    encoded.sort();
    let params = encoded
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&");
    let base = format!(
        "{}&{}&{}",
        out.method.to_uppercase(),
        encode(base_url.as_str()),
        encode(&params)
    );
    let key = format!(
        "{}&{}",
        encode(&f("consumerSecret")),
        encode(&f("accessTokenSecret"))
    );
    let signature = match method.as_str() {
        "PLAINTEXT" => key,
        "HMAC-SHA256" => B64.encode(hmac256(key.as_bytes(), base.as_bytes())),
        "HMAC-SHA512" => {
            let mut mac = <Hmac<sha2::Sha512> as KeyInit>::new_from_slice(key.as_bytes())
                .map_err(|e| AuthError::Invalid(e.to_string()))?;
            mac.update(base.as_bytes());
            B64.encode(mac.finalize().into_bytes())
        }
        _ => {
            let mut mac = <Hmac<sha1::Sha1> as KeyInit>::new_from_slice(key.as_bytes())
                .map_err(|e| AuthError::Invalid(e.to_string()))?;
            mac.update(base.as_bytes());
            B64.encode(mac.finalize().into_bytes())
        }
    };
    oauth.push(("oauth_signature".into(), signature));
    match f("placement").as_str() {
        "query" => {
            for (k, v) in &oauth {
                out.url = add_query(&out.url, k, v);
            }
        }
        _ => {
            let realm = f("realm");
            let mut parts: Vec<String> = Vec::new();
            if !realm.is_empty() {
                parts.push(format!("realm=\"{}\"", encode(&realm)));
            }
            parts.extend(oauth.iter().map(|(k, v)| format!("{k}=\"{}\"", encode(v))));
            out.set_header("Authorization", format!("OAuth {}", parts.join(", ")));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use thunderapi_collection::yaml::parse;

    fn auth(yaml: &str) -> Auth {
        thunderapi_collection::convert::read_auth(Some(&parse(yaml).unwrap()))
    }

    fn out(url: &str) -> Outgoing {
        Outgoing {
            method: "GET".into(),
            url: url.into(),
            ..Outgoing::default()
        }
    }

    #[test]
    fn basic_bearer_and_api_key() {
        let mut o = out("https://x/a");
        apply(
            &auth("type: basic\nusername: Aladdin\npassword: open sesame\n"),
            &mut o,
        )
        .unwrap();
        assert_eq!(
            o.header("authorization"),
            Some("Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ==")
        );
        apply(&auth("type: bearer\ntoken: t0k\n"), &mut o).unwrap();
        assert_eq!(o.header("Authorization"), Some("Bearer t0k"));
        apply(
            &auth("type: apikey\nkey: api_key\nvalue: a b\nplacement: query\n"),
            &mut o,
        )
        .unwrap();
        assert_eq!(o.url, "https://x/a?api_key=a+b");
        apply(
            &auth("type: apikey\nkey: X-Key\nvalue: v\nplacement: header\n"),
            &mut o,
        )
        .unwrap();
        assert_eq!(o.header("x-key"), Some("v"));
    }

    /// The example of RFC 2617, section 3.5.
    #[test]
    fn digest_rfc_2617() {
        let challenge = r#"Digest realm="testrealm@host.com", qop="auth,auth-int", nonce="dcd98b7102dd2f0e8b11d0f600bfb0c093", opaque="5ccc069c403ebaf9f0171e9517f40e41""#;
        let header = digest_answer(
            challenge,
            "GET",
            "http://www.nowhere.org/dir/index.html",
            "Mufasa",
            "Circle Of Life",
            "0a4f113b",
        )
        .unwrap();
        assert!(
            header.contains("response=\"6629fae49393a05397450978507c4ef1\""),
            "{header}"
        );
        assert!(header.contains("opaque=\"5ccc069c403ebaf9f0171e9517f40e41\""));
    }

    /// The `get-vanilla` case of AWS's test suite (with the content hash header it adds).
    #[test]
    fn aws_signature_is_stable() {
        let a = auth(
            "type: awsv4\naccessKeyId: AKIDEXAMPLE\nsecretAccessKey: wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY\nservice: service\nregion: us-east-1\n",
        );
        let mut o = out("https://example.amazonaws.com/");
        let when: jiff::Timestamp = "2015-08-30T12:36:00Z".parse().unwrap();
        aws_v4(&a, &mut o, when).unwrap();
        let header = o.header("authorization").unwrap();
        assert!(header.starts_with(
            "AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20150830/us-east-1/service/aws4_request, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature="
        ));
        assert_eq!(o.header("x-amz-date"), Some("20150830T123600Z"));
    }

    #[test]
    fn oauth1_signature_of_rfc_5849() {
        // The example of RFC 5849, section 1.2 (signature of the resource request).
        let a = auth(
            "type: oauth1\nconsumerKey: dpf43f3p2l4k3l03\nconsumerSecret: kd94hf93k423kf44\naccessToken: nnch734d00sl2jdk\naccessTokenSecret: pfkkdhi9sl3r4s00\nsignatureMethod: HMAC-SHA1\ntimestamp: \"1191242096\"\nnonce: kllo9940pd9333jh\nrealm: Photos\n",
        );
        let mut o = out("http://photos.example.net/photos?file=vacation.jpg&size=original");
        oauth1(&a, &mut o).unwrap();
        let header = o.header("authorization").unwrap();
        assert!(
            header.contains("oauth_signature=\"tR3%2BTy81lMeYAr%2FFid0kMTYa%2FWM%3D\""),
            "{header}"
        );
    }

    #[test]
    fn unsupported_modes_say_so() {
        let mut o = out("https://x");
        assert!(matches!(
            apply(&auth("type: ntlm\n"), &mut o),
            Err(AuthError::Unsupported(_))
        ));
    }
}
