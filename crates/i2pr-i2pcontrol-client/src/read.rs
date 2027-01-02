use crate::{Client, ClientError, EndpointIntent, Next, ReadIntent, ReadReply, WireRequest};

const MAX_EXCHANGES: usize = 4;

/// No raw result map or peer error detail crosses this projection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ReadResult<T> {
    Returned(T),
    Unknown,
    Unavailable,
    Unsupported,
    Failed,
}

fn classify<T>(error: ClientError) -> ReadResult<T> {
    match error {
        ClientError::UnsupportedMethod | ClientError::UnsupportedApi => ReadResult::Unsupported,
        ClientError::Unavailable => ReadResult::Unavailable,
        _ => ReadResult::Failed,
    }
}

/// A single-flight typed read. The caller supplies a bounded response to
/// each request, using one absolute deadline across all exchanges. It must
/// verify the endpoint's transport intent, bound HTTP framing before parsing
/// and never retry or redirect requests. Dropping an unfinished transaction
/// clears its pending operation and token.
pub struct TypedRead<'a, T, S> {
    client: &'a mut Client,
    selection: Option<S>,
    project: fn(S, ReadReply) -> ReadResult<T>,
    request: WireRequest,
    exchanges: usize,
    finished: bool,
}

pub enum ReadStep<'a, T, S> {
    Send(TypedRead<'a, T, S>),
    Returned(ReadResult<T>),
}

impl<T, S> TypedRead<'_, T, S> {
    pub fn endpoint(&self) -> &EndpointIntent {
        self.client.endpoint()
    }

    pub fn request(&self) -> &WireRequest {
        &self.request
    }
}

impl<'a, T, S> TypedRead<'a, T, S> {
    /// Consume the response for the current request. Only the canonical
    /// explicitly token-rejected read may be replayed.
    pub fn complete(mut self, body: &[u8]) -> ReadStep<'a, T, S> {
        match self.client.complete(body) {
            Ok(Next::Send(next)) if self.exchanges < MAX_EXCHANGES => {
                self.request = next;
                self.exchanges += 1;
                ReadStep::Send(self)
            }
            Ok(Next::Returned(reply)) => {
                self.finished = true;
                ReadStep::Returned((self.project)(
                    self.selection.take().expect("one terminal projection"),
                    reply,
                ))
            }
            Err(error) => ReadStep::Returned(classify(error)),
            Ok(Next::Send(_)) => ReadStep::Returned(ReadResult::Failed),
        }
    }
}

impl<T, S> Drop for TypedRead<'_, T, S> {
    fn drop(&mut self) {
        if !self.finished {
            self.client.abort();
        }
    }
}

impl Client {
    pub(crate) fn read_typed<T, S>(
        &mut self,
        intent: ReadIntent,
        selection: S,
        project: fn(S, ReadReply) -> ReadResult<T>,
    ) -> ReadStep<'_, T, S> {
        let request = match self.begin(intent) {
            Ok(request) => request,
            Err(error) => return ReadStep::Returned(classify(error)),
        };
        ReadStep::Send(TypedRead {
            client: self,
            selection: Some(selection),
            project,
            request,
            exchanges: 1,
            finished: false,
        })
    }
}
