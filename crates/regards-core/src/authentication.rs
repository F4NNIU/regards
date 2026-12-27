//! Whether the person's mail server confirmed who a message is from: what it
//! wrote in `Authentication-Results` (RFC 8601) as the message came in. The
//! From line alone proves nothing; anyone can write any address there.
//!
//! A server adds its headers above those the message came with, so of several
//! results the topmost counts: one a forger put in lies below it.

/// What the mail server says of a message's From address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sender {
    /// DMARC passed, or a signature or sending server of the From domain did.
    Confirmed,
    /// It looked, and could not confirm the address.
    Unconfirmed,
    /// It says nothing: not every server checks, or says so.
    NotChecked,
}

/// How much of a message's head is read.
const MAX_HEAD: usize = 256 * 1024;

/// One result: the method (`dmarc`), what came of it (`pass`), and its
/// properties (`header.from`), all lower case.
struct Outcome {
    method: String,
    result: String,
    properties: Vec<(String, String)>,
}

/// What `source`'s receiving server says of `address`, its From.
pub fn sender(source: &[u8], address: &str) -> Sender {
    let Some((_, domain)) = address.rsplit_once('@') else {
        return Sender::Unconfirmed;
    };
    let domain = domain.trim().trim_end_matches('.').to_lowercase();
    let headers = results(source);
    let Some((ours, _)) = headers.first() else {
        return Sender::NotChecked;
    };
    // Some servers write a header per method, each under a name of its own
    // (dmarc.icloud.com, spf.icloud.com); one of another site's is not theirs.
    let ours = site(ours).to_owned();
    let headers: Vec<&Vec<Outcome>> = headers
        .iter()
        .filter(|(server, _)| site(server) == ours)
        .map(|(_, outcomes)| outcomes)
        .collect();
    let topmost = |method: &str| {
        headers
            .iter()
            .find(|outcomes| outcomes.iter().any(|outcome| outcome.method == method))
            .map(|outcomes| {
                outcomes
                    .iter()
                    .filter(|outcome| outcome.method == method)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    let dmarc = topmost("dmarc");
    if let Some(checked) = dmarc.first() {
        let about = checked.property(&["header.from"]);
        if checked.result == "pass" {
            // Said of another address (a second From): not of this one.
            return match about {
                Some(from) if !aligned(domain_of(from), &domain) => Sender::Unconfirmed,
                _ => Sender::Confirmed,
            };
        }
        if checked.result == "fail" {
            return Sender::Unconfirmed;
        }
    }
    // The domain publishes no DMARC policy, or it was not looked up: a pass
    // for the From domain itself says the same.
    let passed = |method: &str, properties: &[&str]| {
        topmost(method).iter().any(|outcome| {
            outcome.result == "pass"
                && outcome
                    .property(properties)
                    .is_some_and(|value| aligned(domain_of(value), &domain))
        })
    };
    if passed("dkim", &["header.d", "header.i"]) || passed("spf", &["smtp.mailfrom", "smtp.mail", "envelope-from"]) {
        Sender::Confirmed
    } else {
        Sender::Unconfirmed
    }
}

impl Outcome {
    /// The first of `names` it has.
    fn property(&self, names: &[&str]) -> Option<&str> {
        names
            .iter()
            .find_map(|name| self.properties.iter().find(|(key, _)| key == name))
            .map(|(_, value)| value.as_str())
    }
}

/// The domain of an address, of `@domain`, or as it is.
fn domain_of(value: &str) -> &str {
    value.rsplit_once('@').map_or(value, |(_, domain)| domain)
}

/// The same domain, or one inside the other (DMARC's relaxed alignment). A
/// single label (`com`) is no one's.
fn aligned(a: &str, b: &str) -> bool {
    let inside = |inner: &str, outer: &str| {
        inner
            .strip_suffix(outer)
            .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
    };
    a.contains('.') && b.contains('.') && (inside(a, b) || inside(b, a))
}

/// The last two labels of a server's name: enough to tell its own headers
/// from another's.
fn site(server: &str) -> &str {
    let mut dots = server.rmatch_indices('.');
    dots.next();
    dots.next().map_or(server, |(at, _)| &server[at + 1..])
}

/// The `Authentication-Results` headers, topmost first: the server's name
/// (empty when it gives none, as Exchange), and its results.
fn results(source: &[u8]) -> Vec<(String, Vec<Outcome>)> {
    let head = String::from_utf8_lossy(&source[..source.len().min(MAX_HEAD)]);
    let mut found: Vec<String> = Vec::new();
    let mut within = false;
    for line in head.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() {
            break;
        }
        if line.starts_with([' ', '\t']) {
            if let (true, Some(last)) = (within, found.last_mut()) {
                last.push_str(line);
            }
            continue;
        }
        let (name, value) = line.split_once(':').unwrap_or((line, ""));
        within = name.trim_end().eq_ignore_ascii_case("authentication-results");
        if within {
            found.push(value.to_owned());
        }
    }
    found.iter().map(|value| parsed(value)).collect()
}

fn parsed(value: &str) -> (String, Vec<Outcome>) {
    let mut parts = pieces(value).into_iter().peekable();
    // The server's name, then maybe a version: no `=` in it.
    let server = parts
        .next_if(|words| words.first().is_none_or(|word| !word.contains('=')))
        .and_then(|words| words.into_iter().next())
        .unwrap_or_default();
    let outcomes = parts
        .filter_map(|words| {
            let mut pairs = words
                .iter()
                .filter_map(|word| word.split_once('='))
                .map(|(key, value)| (key.to_owned(), value.to_owned()));
            let (method, result) = pairs.next()?;
            Some(Outcome {
                // `dkim/1`: the method's version.
                method: method.split('/').next().unwrap_or_default().to_owned(),
                result,
                properties: pairs.collect(),
            })
        })
        .collect();
    (server, outcomes)
}

/// A value's parts between `;`, each as words, lower case: without comments
/// (which may nest), and quoted text without its quotes.
fn pieces(value: &str) -> Vec<Vec<String>> {
    let mut parts: Vec<Vec<String>> = vec![Vec::new()];
    let mut word = String::new();
    let (mut depth, mut quoted) = (0_usize, false);
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' if quoted || depth > 0 => {
                if let (Some(next), 0) = (chars.next(), depth) {
                    word.push(next);
                }
            }
            '"' if depth == 0 => quoted = !quoted,
            _ if quoted => word.push(c),
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ if depth > 0 => {}
            _ if c == ';' || c.is_whitespace() => {
                if !word.is_empty() {
                    let done = std::mem::take(&mut word).to_lowercase();
                    parts.last_mut().expect("never empty").push(done);
                }
                if c == ';' {
                    parts.push(Vec::new());
                }
            }
            _ => word.push(c),
        }
    }
    if !word.is_empty() {
        parts.last_mut().expect("never empty").push(word.to_lowercase());
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::Sender::{Confirmed, NotChecked, Unconfirmed};
    use super::*;

    /// The verdict on a message from news@shop.example with these headers.
    fn of(headers: &str) -> Sender {
        let source = format!(
            "{headers}From: Shop <news@shop.example>\r\nSubject: Sale\r\n\r\nAuthentication-Results: x; dmarc=pass\r\n"
        );
        sender(source.as_bytes(), "news@Shop.example")
    }

    #[test]
    fn dmarc_decides_when_the_server_checked_it() {
        let gmail = |dmarc: &str| {
            format!(
                "Received: by 2002:a05:1 with SMTP id 1;\r\n\
                 Authentication-Results: mx.google.com;\r\n       dkim=pass header.i=@shop.example header.s=a;\r\n\
                 \x20      spf=pass (google.com: domain of b@shop.example; designates 192.0.2.1) smtp.mailfrom=b@shop.example;\r\n\
                 \x20      dmarc={dmarc} (p=REJECT sp=REJECT dis=NONE) header.from=shop.example\r\n"
            )
        };
        assert_eq!(of(&gmail("pass")), Confirmed);
        assert_eq!(of(&gmail("fail")), Unconfirmed);
        // Exchange gives no name of its own.
        let exchange = "Authentication-Results: spf=fail (sender IP is 192.0.2.1) smtp.mailfrom=evil.example; \
                        dkim=none header.d=none;dmarc=fail action=none header.from=shop.example;compauth=fail\r\n";
        assert_eq!(of(exchange), Unconfirmed);
        assert_eq!(of(&exchange.replace("dmarc=fail", "dmarc=pass")), Confirmed);
        // A pass that is about another From line.
        assert_eq!(
            of("Authentication-Results: mx.example.org; dmarc=pass header.from=evil.example\r\n"),
            Unconfirmed
        );
    }

    #[test]
    fn without_a_policy_a_pass_for_the_from_domain_does() {
        let says = |rest: &str| {
            of(&format!(
                "Authentication-Results: mx.example.org; dmarc=none; {rest}\r\n"
            ))
        };
        assert_eq!(says("dkim=pass header.d=mail.shop.example"), Confirmed);
        assert_eq!(
            says("dkim=fail header.d=shop.example; dkim=pass header.d=shop.example"),
            Confirmed
        );
        assert_eq!(says("spf=pass smtp.mailfrom=bounce@shop.example"), Confirmed);
        // Someone's, but not the From domain's.
        assert_eq!(
            says("dkim=pass header.d=evil.example; spf=pass smtp.mailfrom=x@evil.example"),
            Unconfirmed
        );
        assert_eq!(says("dkim=pass header.d=notshop.example"), Unconfirmed);
        assert_eq!(says("dkim=pass header.d=example"), Unconfirmed);
        assert_eq!(of("Authentication-Results: mx.example.org; none\r\n"), Unconfirmed);
    }

    #[test]
    fn a_result_the_message_came_with_does_not_count() {
        let forged = "Authentication-Results: mx.example.org; dmarc=pass header.from=shop.example\r\n";
        assert_eq!(
            of(&format!(
                "Authentication-Results: mx.example.org; dmarc=fail\r\n{forged}"
            )),
            Unconfirmed
        );
        // Under another name, though the server's own says nothing of DMARC.
        let other = forged.replace("mx.example.org", "mx.evil.example");
        assert_eq!(
            of(&format!(
                "Authentication-Results: mx.receiver.test; spf=fail\r\n{other}"
            )),
            Unconfirmed
        );
        // Hidden in a comment or a quoted text.
        assert_eq!(
            of("Authentication-Results: mx.example.org; spf=fail (; dmarc=pass) smtp.mailfrom=\"; dmarc=pass\"\r\n"),
            Unconfirmed
        );
    }

    #[test]
    fn one_server_may_write_several_headers() {
        let icloud = "Authentication-Results: bimi.icloud.com; bimi=skipped\r\n\
                      Authentication-Results: dmarc.icloud.com; dmarc=pass header.from=shop.example\r\n\
                      Authentication-Results: spf.icloud.com; spf=fail\r\n";
        assert_eq!(of(icloud), Confirmed);
    }

    #[test]
    fn nothing_said_is_not_a_failure() {
        assert_eq!(of(""), NotChecked);
        assert_eq!(of("Received: from a by b\r\n"), NotChecked);
        // Odd input neither panics nor confirms.
        for odd in [
            "",
            ";;;",
            "=;=",
            "\"",
            "(((",
            "a; \\",
            "a; dmarc",
            "a; dmarc=",
            "é; spf=pass é=é",
        ] {
            assert_eq!(of(&format!("Authentication-Results: {odd}\r\n")), Unconfirmed, "{odd}");
        }
        assert_eq!(sender(b"", "no address"), Unconfirmed);
    }
}
