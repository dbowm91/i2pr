//! Typed selected-book reads, with no mutation or subscription operations.
use std::collections::BTreeSet;

use i2pr_i2pcontrol::{BookType, MAX_DESTINATION_LEN, MAX_HOSTNAME_LEN, MAX_LIST_ITEMS};
use serde_json::Value;

use crate::{
    Client, ReadIntent, ReadReply, RouterField,
    read::{ReadResult, ReadStep, TypedRead},
};

/// Address mapping reported by the selected book; not cryptographic identity
/// validation. Private entries must not be logged or persisted by a UI.
#[derive(Clone, Eq, PartialEq)]
pub struct BookEntry {
    pub hostname: String,
    pub destination: String,
}

pub type BookResult = ReadResult<Vec<BookEntry>>;
pub type BookRead<'a> = TypedRead<'a, Vec<BookEntry>, BookType>;
pub type BookStep<'a> = ReadStep<'a, Vec<BookEntry>, BookType>;

fn selector(book: BookType) -> RouterField {
    match book {
        BookType::Private => RouterField::PrivateBook,
        BookType::Local => RouterField::LocalBook,
        BookType::Router => RouterField::RouterBook,
        BookType::Published => RouterField::PublishedBook,
    }
}

// Exact I2PR owner-gap response, only for the same selected book. Other
// errors, including unknown methods or invalid params, keep their own class.
pub(crate) fn owner_gap(field: RouterField) -> Option<&'static str> {
    Some(match field {
        RouterField::PrivateBook => {
            "i2p.router.addressbook.private.list not available (Plan 294: canonical AddressBook unpublished)"
        }
        RouterField::LocalBook => {
            "i2p.router.addressbook.local.list not available (Plan 294: canonical AddressBook unpublished)"
        }
        RouterField::RouterBook => {
            "i2p.router.addressbook.router.list not available (Plan 294: canonical AddressBook unpublished)"
        }
        RouterField::PublishedBook => {
            "i2p.router.addressbook.published.list not available (Plan 294: canonical AddressBook unpublished)"
        }
        _ => return None,
    })
}

fn hostname(text: &str) -> bool {
    text.len() <= MAX_HOSTNAME_LEN
        && text.strip_suffix(".i2p").is_some_and(|labels| {
            labels.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
            })
        })
}

fn destination(text: &str) -> bool {
    // Bounded I2P Base64 text only; cryptographic/key-policy checks belong to
    // the resolver/consumer, not the runtime-neutral display client.
    let core = text.trim_end_matches('=');
    text.len() >= 516
        && text.len() <= MAX_DESTINATION_LEN
        && text.len().is_multiple_of(4)
        && text.len() - core.len() <= 2
        && core
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'~'))
}

fn project(book: BookType, reply: ReadReply) -> BookResult {
    let mut map = reply.into_result();
    let Some(Value::Array(rows)) = map.remove(selector(book).key()) else {
        return ReadResult::Unknown;
    };
    if rows.len() > MAX_LIST_ITEMS {
        return ReadResult::Unknown;
    }
    let mut entries = Vec::with_capacity(rows.len());
    let mut seen = BTreeSet::new();
    for row in &rows {
        let (Some(name), Some(address)) = (
            row.get("hostname").and_then(Value::as_str),
            row.get("destination").and_then(Value::as_str),
        ) else {
            return ReadResult::Unknown;
        };
        if !hostname(name) || !destination(address) || !seen.insert(name) {
            return ReadResult::Unknown;
        }
        entries.push(BookEntry {
            hostname: name.to_owned(),
            destination: address.to_owned(),
        });
    }
    entries.sort_unstable_by(|a, b| a.hostname.cmp(&b.hostname));
    ReadResult::Returned(entries)
}

impl Client {
    /// Reads exactly one chosen book using the canonical RouterInfo selector.
    /// An explicit empty array is different from an unavailable or failed read.
    pub fn read_book(&mut self, book: BookType) -> BookStep<'_> {
        self.read_typed(ReadIntent::RouterInfo(selector(book)), book, project)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EndpointIntent;
    use serde_json::json;
    use zeroize::Zeroizing;

    #[test]
    fn selected_books_do_not_accept_cross_book_or_partial_results() {
        let mut client = Client::new(
            EndpointIntent::http_loopback("127.0.0.1", 7650, "/").unwrap(),
            Zeroizing::new("fixture-password".into()),
        )
        .unwrap();
        let complete = |id, result| {
            serde_json::to_vec(&json!({"jsonrpc":"2.0","id":id,"result":result})).unwrap()
        };
        let BookStep::Send(auth) = client.read_book(BookType::Local) else {
            panic!()
        };
        let id = auth.request().id();
        let BookStep::Send(read) =
            auth.complete(&complete(id, json!({"API":1,"Token":"fixture-token"})))
        else {
            panic!()
        };
        let id = read.request().id();
        assert!(
            matches!(read.complete(&complete(id,json!({"i2p.router.addressbook.local.list":[]}))),BookStep::Returned(ReadResult::Returned(rows)) if rows.is_empty())
        );
        let row = json!({"hostname":"fixture.i2p","destination":"A".repeat(516)});
        let BookStep::Send(read) = client.read_book(BookType::Router) else {
            panic!()
        };
        let id = read.request().id();
        assert!(
            matches!(read.complete(&complete(id,json!({"i2p.router.addressbook.router.list":[row.clone()]}))),BookStep::Returned(ReadResult::Returned(rows)) if rows.len()==1&&rows[0].hostname=="fixture.i2p")
        );
        let BookStep::Send(read) = client.read_book(BookType::Private) else {
            panic!()
        };
        let id = read.request().id();
        assert!(matches!(
            read.complete(&complete(
                id,
                json!({"i2p.router.addressbook.private.list":[row.clone(),row.clone()]})
            )),
            BookStep::Returned(ReadResult::Unknown)
        ));
        let BookStep::Send(read) = client.read_book(BookType::Published) else {
            panic!()
        };
        let id = read.request().id();
        assert!(matches!(
            read.complete(&complete(
                id,
                json!({"i2p.router.addressbook.local.list":[row]})
            )),
            BookStep::Returned(ReadResult::Failed)
        ));
    }
}
