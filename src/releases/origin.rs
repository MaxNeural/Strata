// Only the publisher's build can choose a server. This parser is shared
// by build.rs and WinHTTP so configuration errors stop the build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Origin<'a> {
    pub host: &'a str,
    pub port: u16,
    pub directory: &'a str,
}

pub fn parse(url: &str) -> Option<Origin<'_>> {
    let base = url.strip_prefix("https://")?;
    let boundary = base.find('/').unwrap_or(base.len());
    let (authority, path) = base.split_at(boundary);
    let (host, port) = if let Some((h, p)) = authority.split_once(':') {
        if p.len() > 5 || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        (h, p.parse::<u16>().ok()?)
    } else {
        (authority, 443)
    };
    if port == 0
        || host.len() > 253
        || host.split('.').any(|part| {
            part.is_empty()
                || part.len() > 63
                || part.starts_with('-')
                || part.ends_with('-')
                || !part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return None;
    }
    let directory = path.strip_suffix('/').unwrap_or(path);
    if directory.len() > 1024
        || directory.split('/').skip(1).any(|part| {
            matches!(part, "" | "." | "..")
                || !part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        })
    {
        return None;
    }
    Some(Origin {
        host,
        port,
        directory,
    })
}
