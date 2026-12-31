//! Application-side Rust API for the managed-app wire contract.
//!
//! The core crate has no runtime or socket dependency. Enable `tokio-adapter`
//! to use the generic framed session with any Tokio `AsyncRead`/`AsyncWrite`.
//! It never grants capabilities or creates host network connections.

#![forbid(unsafe_code)]

pub use i2pr_app_proto as protocol;
pub use i2pr_app_proto::datagram;

#[cfg(feature = "tokio-adapter")]
mod tokio_session {
    use std::collections::{BTreeSet, VecDeque};
    use std::future::{Future, poll_fn};
    use std::sync::atomic::{AtomicU32, Ordering};

    use i2pr_app_proto::{
        AppId, AppRequestOutcome, AppService, AppToHostMessage, Capability, FRAME_HEADER_BYTES,
        Frame, FrameKind, Handshake, HostToAppMessage, MAX_FRAME_PAYLOAD_BYTES, MAX_STREAMS,
        PROTOCOL_MAJOR, PROTOCOL_MINOR, RequestId, Role, decode_host_to_app_control,
        encode_app_to_host_control,
    };
    use thiserror::Error;
    use tokio_app::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

    static NEXT_REQUEST: AtomicU32 = AtomicU32::new(1);
    const MAX_PENDING_CONTROLS: usize = 128;
    const MAX_PENDING_FRAMES: usize = 128;

    #[derive(Debug, Error)]
    pub enum SdkError {
        #[error("managed-app I/O failed")]
        Io(#[from] std::io::Error),
        #[error("managed-app protocol rejected the frame")]
        Protocol,
        #[error("managed-app frame exceeded its bound")]
        FrameLimit,
        #[error("managed-app stream limit reached")]
        StreamLimit,
        #[error("managed-app session is closed")]
        Closed,
        #[error("managed-app host refused the request")]
        Refused,
        #[error("the host did not grant the required capability")]
        CapabilityDenied,
    }

    /// Why the caller's stop future completed.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum StopReason {
        Deadline,
        Cancelled,
    }

    /// The operation's state after an observed stop.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum StopDisposition {
        /// No new operation was started.
        NotStarted,
        /// Reads can resume; any earlier staged output is retained.
        Resumable,
        /// This send was staged and may complete during the next operation.
        SendPending,
        /// A host mutation is ambiguous; drop the session.
        Terminal,
    }

    #[derive(Debug, Error)]
    pub enum OperationError {
        #[error(transparent)]
        Session(#[from] SdkError),
        #[error("managed-app operation stopped: {reason:?} ({disposition:?})")]
        Stopped {
            reason: StopReason,
            disposition: StopDisposition,
        },
    }

    async fn until<T>(
        operation: impl Future<Output = Result<T, SdkError>>,
        stop: impl Future<Output = StopReason>,
    ) -> Result<Result<T, SdkError>, StopReason> {
        let mut operation = std::pin::pin!(operation);
        let mut stop = std::pin::pin!(stop);
        poll_fn(|cx| {
            if let std::task::Poll::Ready(reason) = stop.as_mut().poll(cx) {
                return std::task::Poll::Ready(Err(reason));
            }
            operation.as_mut().poll(cx).map(Ok)
        })
        .await
    }

    /// One decoded host event in channel order.
    pub enum AppEvent {
        Control(HostToAppMessage),
        Data(Frame),
    }

    /// Owns the application side of the inherited byte channel. Callers own
    /// runtime, cancellation, task scheduling, and any host-specific pipes.
    pub struct AppSession<R, W> {
        reader: R,
        writer: W,
        next_stream: u32,
        streams: BTreeSet<u32>,
        pending_events: VecDeque<AppEvent>,
        pending_read: Vec<u8>,
        pending_read_offset: usize,
        failed: bool,
        operation_in_progress: bool,
        capabilities: BTreeSet<Capability>,
        pending_write: Option<Vec<u8>>,
        pending_write_offset: usize,
        pending_flush: bool,
    }

    impl<R, W> AppSession<R, W>
    where
        R: AsyncRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        pub async fn connect(
            reader: R,
            writer: W,
            app_id: AppId,
            instance_id: String,
        ) -> Result<Self, SdkError> {
            Self::connect_with_minor(reader, writer, app_id, instance_id, PROTOCOL_MINOR).await
        }

        /// Selects the supported minor declared by the signed application package.
        pub async fn connect_with_minor(
            reader: R,
            mut writer: W,
            app_id: AppId,
            instance_id: String,
            minor: u8,
        ) -> Result<Self, SdkError> {
            if minor > i2pr_app_proto::MAX_PROTOCOL_MINOR {
                return Err(SdkError::Protocol);
            }
            let handshake = Handshake {
                role: Role::Application,
                major: PROTOCOL_MAJOR,
                minor,
            };
            writer.write_all(&handshake.encode()).await?;
            writer.flush().await?;
            let instance_id = i2pr_app_proto::AppInstanceId::parse(&instance_id)
                .map_err(|_| SdkError::Protocol)?;
            let request_id_value = request_id()?;
            let message = AppToHostMessage::Hello {
                request_id: request_id_value,
                app_id,
                instance_id,
                protocol_major: PROTOCOL_MAJOR,
                protocol_minor: minor,
            };
            write_control(&mut writer, &message).await?;
            let mut session = Self {
                reader,
                writer,
                next_stream: 1,
                streams: BTreeSet::new(),
                pending_events: VecDeque::new(),
                pending_read: vec![0; FRAME_HEADER_BYTES],
                pending_read_offset: 0,
                failed: false,
                operation_in_progress: false,
                capabilities: BTreeSet::new(),
                pending_write: None,
                pending_write_offset: 0,
                pending_flush: false,
            };
            match session.recv_control().await? {
                HostToAppMessage::Reply {
                    request_id: response,
                    outcome: i2pr_app_proto::AppRequestOutcome::Succeeded,
                } if response == request_id_value => {}
                _ => return Err(SdkError::Protocol),
            }
            let HostToAppMessage::Capabilities { capabilities } = session.recv_control().await?
            else {
                return Err(SdkError::Protocol);
            };
            if minor < i2pr_app_proto::DATAGRAM_PROTOCOL_MINOR
                && capabilities.contains(&Capability::SamDatagram)
            {
                return Err(SdkError::Protocol);
            }
            session.capabilities = capabilities.into_iter().collect();
            Ok(session)
        }

        /// Returns the effective capability set supplied by the host.
        pub fn capabilities(&self) -> impl Iterator<Item = Capability> + '_ {
            self.capabilities.iter().copied()
        }

        pub async fn open(&mut self, service: AppService) -> Result<u32, SdkError> {
            self.ensure_ready()?;
            let required = match service {
                AppService::Sam => Capability::Sam,
                AppService::I2cp => Capability::I2cp,
                AppService::ControlScoped => Capability::ControlScoped,
                AppService::SamDatagram => Capability::SamDatagram,
            };
            if !self.capabilities.contains(&required) {
                return Err(SdkError::CapabilityDenied);
            }
            if self.streams.len() >= MAX_STREAMS {
                return Err(SdkError::StreamLimit);
            }
            let stream_id = self.next_stream;
            self.next_stream = self
                .next_stream
                .checked_add(1)
                .ok_or(SdkError::StreamLimit)?;
            let request_id = request_id()?;
            self.operation_in_progress = true;
            self.write_control(&AppToHostMessage::Open {
                request_id,
                stream_id,
                service,
            })
            .await?;
            let outcome = self.wait_reply(request_id).await?;
            if !matches!(outcome, AppRequestOutcome::Succeeded) {
                self.operation_in_progress = false;
                return Err(SdkError::Refused);
            }
            if self.streams.len() >= MAX_STREAMS || !self.streams.insert(stream_id) {
                return Err(SdkError::StreamLimit);
            }
            self.operation_in_progress = false;
            Ok(stream_id)
        }

        pub async fn publish_local_service(
            &mut self,
            service_name: String,
            preferred_port: Option<u16>,
        ) -> Result<(u32, u16), SdkError> {
            self.ensure_ready()?;
            if !self.capabilities.contains(&Capability::LocalService) {
                return Err(SdkError::CapabilityDenied);
            }
            let request_id = request_id()?;
            self.operation_in_progress = true;
            self.write_control(&AppToHostMessage::PublishLocalService {
                request_id,
                service_name,
                preferred_port,
            })
            .await?;
            loop {
                match self.next_control().await? {
                    HostToAppMessage::LocalServicePublished {
                        request_id: response,
                        service_id,
                        port,
                    } if response == request_id => {
                        self.operation_in_progress = false;
                        return Ok((service_id, port));
                    }
                    HostToAppMessage::Reply {
                        request_id: response,
                        outcome: AppRequestOutcome::Failed(_),
                    } if response == request_id => {
                        self.operation_in_progress = false;
                        return Err(SdkError::Refused);
                    }
                    other => self.queue_control(other)?,
                }
            }
        }

        pub async fn unpublish_local_service(&mut self, service_id: u32) -> Result<(), SdkError> {
            self.ensure_ready()?;
            if !self.capabilities.contains(&Capability::LocalService) {
                return Err(SdkError::CapabilityDenied);
            }
            let request_id = request_id()?;
            self.operation_in_progress = true;
            self.write_control(&AppToHostMessage::UnpublishLocalService {
                request_id,
                service_id,
            })
            .await?;
            loop {
                match self.next_control().await? {
                    HostToAppMessage::LocalServiceUnpublished {
                        request_id: response,
                        ..
                    } if response == request_id => {
                        self.operation_in_progress = false;
                        return Ok(());
                    }
                    HostToAppMessage::Reply {
                        request_id: response,
                        outcome: AppRequestOutcome::Failed(_),
                    } if response == request_id => {
                        self.operation_in_progress = false;
                        return Err(SdkError::Refused);
                    }
                    other => self.queue_control(other)?,
                }
            }
        }

        /// Cancelling after a write begins leaves one pending frame, which
        /// the next operation drains exactly once. Do not retry the same send.
        pub async fn send(&mut self, stream_id: u32, bytes: &[u8]) -> Result<(), SdkError> {
            self.ensure_ready()?;
            if bytes.len() > MAX_FRAME_PAYLOAD_BYTES {
                return Err(SdkError::FrameLimit);
            }
            if !self.streams.contains(&stream_id) {
                return Err(SdkError::Closed);
            }
            let frame = Frame {
                kind: FrameKind::Data,
                stream_id,
                payload: bytes.to_vec(),
            }
            .encode()
            .map_err(|_| SdkError::Protocol)?;
            self.write_frame(frame).await?;
            Ok(())
        }

        /// A stop future is polled before channel work on every poll. Its
        /// owner must provide wakeups for deadline/cancellation readiness.
        /// Partial read and earlier output bytes are retained on stop.
        pub async fn next_event_until(
            &mut self,
            stop: impl Future<Output = StopReason>,
        ) -> Result<AppEvent, OperationError> {
            self.ensure_ready()?;
            until(self.next_event(), stop)
                .await
                .map_err(|reason| OperationError::Stopped {
                    reason,
                    disposition: StopDisposition::Resumable,
                })?
                .map_err(Into::into)
        }

        /// Drains previous output before attempting a new send, so an observed
        /// stop identifies whether this particular send was staged.
        pub async fn send_until(
            &mut self,
            stream_id: u32,
            bytes: &[u8],
            stop: impl Future<Output = StopReason>,
        ) -> Result<(), OperationError> {
            self.ensure_ready()?;
            if bytes.len() > MAX_FRAME_PAYLOAD_BYTES {
                return Err(SdkError::FrameLimit.into());
            }
            if !self.streams.contains(&stream_id) {
                return Err(SdkError::Closed.into());
            }
            let mut stop = std::pin::pin!(stop);
            until(self.finish_pending_output(), stop.as_mut())
                .await
                .map_err(|reason| OperationError::Stopped {
                    reason,
                    disposition: StopDisposition::NotStarted,
                })??;
            match until(self.send(stream_id, bytes), stop.as_mut()).await {
                Ok(result) => result.map_err(Into::into),
                Err(reason) => Err(OperationError::Stopped {
                    reason,
                    disposition: if self.pending_write.is_some() || self.pending_flush {
                        StopDisposition::SendPending
                    } else {
                        StopDisposition::NotStarted
                    },
                }),
            }
        }

        /// Stops an open without replaying an ambiguous host mutation.
        pub async fn open_until(
            &mut self,
            service: AppService,
            stop: impl Future<Output = StopReason>,
        ) -> Result<u32, OperationError> {
            self.ensure_ready()?;
            let result = until(self.open(service), stop).await;
            self.mutation_result(result)
        }

        /// Stops a publish without replaying an ambiguous host mutation.
        pub async fn publish_local_service_until(
            &mut self,
            service_name: String,
            preferred_port: Option<u16>,
            stop: impl Future<Output = StopReason>,
        ) -> Result<(u32, u16), OperationError> {
            self.ensure_ready()?;
            let result = until(
                self.publish_local_service(service_name, preferred_port),
                stop,
            )
            .await;
            self.mutation_result(result)
        }

        /// Stops an unpublish without replaying an ambiguous host mutation.
        pub async fn unpublish_local_service_until(
            &mut self,
            service_id: u32,
            stop: impl Future<Output = StopReason>,
        ) -> Result<(), OperationError> {
            self.ensure_ready()?;
            let result = until(self.unpublish_local_service(service_id), stop).await;
            self.mutation_result(result)
        }

        /// Stops a close without replaying an ambiguous host mutation.
        pub async fn close_stream_until(
            &mut self,
            stream_id: u32,
            stop: impl Future<Output = StopReason>,
        ) -> Result<(), OperationError> {
            self.ensure_ready()?;
            let result = until(self.close_stream(stream_id), stop).await;
            self.mutation_result(result)
        }

        fn mutation_result<T>(
            &self,
            result: Result<Result<T, SdkError>, StopReason>,
        ) -> Result<T, OperationError> {
            match result {
                Ok(result) => result.map_err(Into::into),
                Err(reason) => Err(OperationError::Stopped {
                    reason,
                    disposition: if self.operation_in_progress {
                        StopDisposition::Terminal
                    } else {
                        StopDisposition::NotStarted
                    },
                }),
            }
        }

        /// Returns the oldest queued event, then reads one new wire frame.
        /// Prefer this over separate data/control reads when dispatching
        /// multiple streams. Cancelling a pending read preserves partial bytes.
        pub async fn next_event(&mut self) -> Result<AppEvent, SdkError> {
            self.ensure_ready()?;
            self.finish_pending_output().await?;
            if let Some(event) = self.pending_events.pop_front() {
                return Ok(event);
            }
            self.read_event().await
        }

        /// Legacy data-only read. Controls remain queued for the caller.
        pub async fn receive(&mut self) -> Result<Frame, SdkError> {
            self.ensure_ready()?;
            self.finish_pending_output().await?;
            while let Some(index) = self
                .pending_events
                .iter()
                .position(|e| matches!(e, AppEvent::Data(_)))
            {
                if let Some(AppEvent::Data(frame)) = self.pending_events.remove(index)
                    && self.streams.contains(&frame.stream_id)
                {
                    return Ok(frame);
                }
            }
            loop {
                match self.read_event().await? {
                    AppEvent::Data(frame) => return Ok(frame),
                    other => self.queue_event(other)?,
                }
            }
        }

        /// Legacy control-only read. Data remains queued for the caller.
        pub async fn recv_control(&mut self) -> Result<HostToAppMessage, SdkError> {
            self.ensure_ready()?;
            self.finish_pending_output().await?;
            if let Some(index) = self
                .pending_events
                .iter()
                .position(|e| matches!(e, AppEvent::Control(_)))
                && let Some(AppEvent::Control(message)) = self.pending_events.remove(index)
            {
                return Ok(message);
            }
            self.next_control().await
        }

        async fn next_control(&mut self) -> Result<HostToAppMessage, SdkError> {
            loop {
                match self.read_event().await? {
                    AppEvent::Control(message) => return Ok(message),
                    other => self.queue_event(other)?,
                }
            }
        }

        async fn read_event(&mut self) -> Result<AppEvent, SdkError> {
            let result = self.read_event_inner().await;
            if result.is_err() {
                self.failed = true;
            }
            result
        }

        async fn read_event_inner(&mut self) -> Result<AppEvent, SdkError> {
            let frame = read_frame(
                &mut self.reader,
                &mut self.pending_read,
                &mut self.pending_read_offset,
            )
            .await?;
            match frame.kind {
                FrameKind::Data if self.streams.contains(&frame.stream_id) => {
                    Ok(AppEvent::Data(frame))
                }
                FrameKind::Data => Err(SdkError::Protocol),
                FrameKind::Control => {
                    let message = decode_host_to_app_control(&frame.payload)
                        .map_err(|_| SdkError::Protocol)?;
                    self.apply_stream_event(&message)?;
                    Ok(AppEvent::Control(message))
                }
            }
        }

        fn ensure_ready(&self) -> Result<(), SdkError> {
            if self.failed || self.operation_in_progress {
                Err(SdkError::Closed)
            } else {
                Ok(())
            }
        }

        async fn wait_reply(&mut self, id: RequestId) -> Result<AppRequestOutcome, SdkError> {
            loop {
                let message = self.next_control().await?;
                if let HostToAppMessage::Reply {
                    request_id,
                    outcome,
                } = message
                {
                    if request_id == id {
                        return Ok(outcome);
                    }
                    self.queue_control(HostToAppMessage::Reply {
                        request_id,
                        outcome,
                    })?;
                } else {
                    self.queue_control(message)?;
                }
            }
        }

        fn queue_control(&mut self, message: HostToAppMessage) -> Result<(), SdkError> {
            self.queue_event(AppEvent::Control(message))
        }

        fn queue_event(&mut self, event: AppEvent) -> Result<(), SdkError> {
            let control = matches!(&event, AppEvent::Control(_));
            let count = self
                .pending_events
                .iter()
                .filter(|e| control == matches!(e, AppEvent::Control(_)))
                .count();
            let limit = if control {
                MAX_PENDING_CONTROLS
            } else {
                MAX_PENDING_FRAMES
            };
            if count >= limit {
                self.failed = true;
                return Err(SdkError::StreamLimit);
            }
            self.pending_events.push_back(event);
            Ok(())
        }

        fn apply_stream_event(&mut self, message: &HostToAppMessage) -> Result<(), SdkError> {
            match message {
                HostToAppMessage::LocalServiceIncoming { stream_id, .. } => {
                    if !self.capabilities.contains(&Capability::LocalService)
                        || self.streams.contains(stream_id)
                    {
                        return Err(SdkError::Protocol);
                    }
                    if self.streams.len() >= MAX_STREAMS {
                        return Err(SdkError::StreamLimit);
                    }
                    self.streams.insert(*stream_id);
                }
                HostToAppMessage::StreamClosed { stream_id }
                | HostToAppMessage::StreamReset { stream_id, .. } => {
                    self.streams.remove(stream_id);
                }
                _ => {}
            }
            Ok(())
        }

        pub async fn close_stream(&mut self, stream_id: u32) -> Result<(), SdkError> {
            self.ensure_ready()?;
            if !self.streams.contains(&stream_id) {
                return Err(SdkError::Closed);
            }
            self.operation_in_progress = true;
            self.write_control(&AppToHostMessage::Close { stream_id })
                .await?;
            self.streams.remove(&stream_id);
            self.operation_in_progress = false;
            Ok(())
        }

        async fn write_control(&mut self, message: &AppToHostMessage) -> Result<(), SdkError> {
            let payload = encode_app_to_host_control(message).map_err(|_| SdkError::Protocol)?;
            let frame = Frame {
                kind: FrameKind::Control,
                stream_id: 0,
                payload,
            }
            .encode()
            .map_err(|_| SdkError::Protocol)?;
            self.write_frame(frame).await
        }

        async fn write_frame(&mut self, frame: Vec<u8>) -> Result<(), SdkError> {
            let result = self.write_frame_inner(frame).await;
            if result.is_err() {
                self.failed = true;
            }
            result
        }

        async fn write_frame_inner(&mut self, frame: Vec<u8>) -> Result<(), SdkError> {
            // A cancelled write keeps its frame and byte offset in the session.
            // The next operation must finish it before writing a later frame.
            if self.pending_write.is_some() {
                self.drain_pending_frame().await?;
            }
            if self.pending_flush {
                self.writer.flush().await?;
                self.pending_flush = false;
            }
            self.pending_write = Some(frame);
            self.pending_write_offset = 0;
            self.drain_pending_frame().await?;
            if self.pending_flush {
                self.writer.flush().await?;
                self.pending_flush = false;
            }
            Ok(())
        }

        async fn finish_pending_output(&mut self) -> Result<(), SdkError> {
            let result = self.finish_pending_output_inner().await;
            if result.is_err() {
                self.failed = true;
            }
            result
        }

        async fn finish_pending_output_inner(&mut self) -> Result<(), SdkError> {
            if self.pending_write.is_some() {
                self.drain_pending_frame().await?;
            }
            if self.pending_flush {
                self.writer.flush().await?;
                self.pending_flush = false;
            }
            Ok(())
        }

        async fn drain_pending_frame(&mut self) -> Result<(), SdkError> {
            let writer = &mut self.writer;
            let pending_write = &self.pending_write;
            let offset = &mut self.pending_write_offset;
            poll_fn(|cx| {
                let Some(bytes) = pending_write.as_ref() else {
                    return std::task::Poll::Ready(Err(std::io::Error::other(
                        "missing pending frame",
                    )));
                };
                while *offset < bytes.len() {
                    match std::pin::Pin::new(&mut *writer).poll_write(cx, &bytes[*offset..]) {
                        std::task::Poll::Ready(Ok(0)) => {
                            return std::task::Poll::Ready(Err(std::io::Error::new(
                                std::io::ErrorKind::WriteZero,
                                "zero-length managed-app write",
                            )));
                        }
                        std::task::Poll::Ready(Ok(count)) => *offset += count,
                        std::task::Poll::Ready(Err(error)) => {
                            return std::task::Poll::Ready(Err(error));
                        }
                        std::task::Poll::Pending => return std::task::Poll::Pending,
                    }
                }
                std::task::Poll::Ready(Ok(()))
            })
            .await?;
            self.pending_write = None;
            self.pending_write_offset = 0;
            self.pending_flush = true;
            Ok(())
        }
    }

    async fn write_control<W: AsyncWrite + Unpin>(
        writer: &mut W,
        message: &AppToHostMessage,
    ) -> Result<(), SdkError> {
        let payload = encode_app_to_host_control(message).map_err(|_| SdkError::Protocol)?;
        let frame = Frame {
            kind: FrameKind::Control,
            stream_id: 0,
            payload,
        }
        .encode()
        .map_err(|_| SdkError::Protocol)?;
        writer.write_all(&frame).await?;
        writer.flush().await?;
        Ok(())
    }

    async fn read_frame<R: AsyncRead + Unpin>(
        reader: &mut R,
        bytes: &mut Vec<u8>,
        offset: &mut usize,
    ) -> Result<Frame, SdkError> {
        loop {
            while *offset < bytes.len() {
                let count = reader.read(&mut bytes[*offset..]).await?;
                if count == 0 {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::UnexpectedEof,
                        "managed-app frame ended",
                    )
                    .into());
                }
                *offset += count;
            }
            let len = u32::from_be_bytes(bytes[8..12].try_into().map_err(|_| SdkError::Protocol)?)
                as usize;
            if len > MAX_FRAME_PAYLOAD_BYTES {
                return Err(SdkError::FrameLimit);
            }
            let total = FRAME_HEADER_BYTES
                .checked_add(len)
                .ok_or(SdkError::FrameLimit)?;
            if bytes.len() < total {
                bytes.resize(total, 0);
                continue;
            }
            let (frame, consumed) = Frame::decode(bytes).map_err(|_| SdkError::Protocol)?;
            if consumed != total {
                return Err(SdkError::Protocol);
            }
            bytes.truncate(FRAME_HEADER_BYTES);
            *offset = 0;
            return Ok(frame);
        }
    }

    fn request_id() -> Result<RequestId, SdkError> {
        let id = NEXT_REQUEST
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                current.checked_add(1)
            })
            .map_err(|_| SdkError::Closed)?;
        RequestId::new(id).map_err(|_| SdkError::Closed)
    }

    pub use AppSession as Session;
    pub use SdkError as Error;

    #[cfg(test)]
    mod event_tests {
        use super::*;
        use std::future::Future;
        use std::pin::{Pin, pin};
        use std::task::{Context, Poll, Waker};

        fn session<R: AsyncRead + Unpin, W: AsyncWrite + Unpin>(
            reader: R,
            writer: W,
        ) -> AppSession<R, W> {
            AppSession {
                reader,
                writer,
                next_stream: 3,
                streams: [1, 2].into_iter().collect(),
                pending_events: VecDeque::new(),
                pending_read: vec![0; FRAME_HEADER_BYTES],
                pending_read_offset: 0,
                failed: false,
                operation_in_progress: false,
                capabilities: [Capability::Sam, Capability::LocalService]
                    .into_iter()
                    .collect(),
                pending_write: None,
                pending_write_offset: 0,
                pending_flush: false,
            }
        }

        fn control(message: HostToAppMessage) -> Vec<u8> {
            Frame {
                kind: FrameKind::Control,
                stream_id: 0,
                payload: i2pr_app_proto::encode_host_to_app_control(&message).unwrap(),
            }
            .encode()
            .unwrap()
        }

        fn data(stream_id: u32, bytes: &[u8]) -> Vec<u8> {
            Frame {
                kind: FrameKind::Data,
                stream_id,
                payload: bytes.to_vec(),
            }
            .encode()
            .unwrap()
        }

        fn health() -> HostToAppMessage {
            HostToAppMessage::Health {
                state: "ready".into(),
                detail: None,
            }
        }

        #[test]
        fn queued_events_preserve_wire_order_and_stream_lifecycle() {
            futures_executor::block_on(async {
                let (reader, mut host) = tokio_app::io::duplex(4096);
                let mut session = session(reader, tokio_app::io::sink());
                let incoming = HostToAppMessage::LocalServiceIncoming {
                    service_id: 1,
                    stream_id: u32::MAX,
                };
                let close = HostToAppMessage::StreamClosed { stream_id: 1 };
                let reset = HostToAppMessage::StreamReset {
                    stream_id: 2,
                    reason: "closed".into(),
                };
                let id = RequestId::new(55).unwrap();
                for frame in [
                    data(1, b"first"),
                    control(incoming.clone()),
                    data(u32::MAX, b"accepted"),
                    control(close.clone()),
                    data(2, b"second"),
                    control(reset.clone()),
                    control(HostToAppMessage::Reply {
                        request_id: id,
                        outcome: AppRequestOutcome::Succeeded,
                    }),
                    control(health()),
                ] {
                    host.write_all(&frame).await.unwrap();
                }
                assert_eq!(
                    session.wait_reply(id).await.unwrap(),
                    AppRequestOutcome::Succeeded
                );
                assert!(
                    matches!(session.next_event().await.unwrap(), AppEvent::Data(f) if f.stream_id == 1 && f.payload == b"first")
                );
                assert!(
                    matches!(session.next_event().await.unwrap(), AppEvent::Control(m) if m == incoming)
                );
                assert!(
                    matches!(session.next_event().await.unwrap(), AppEvent::Data(f) if f.stream_id == u32::MAX && f.payload == b"accepted")
                );
                assert!(
                    matches!(session.next_event().await.unwrap(), AppEvent::Control(m) if m == close)
                );
                assert!(
                    matches!(session.next_event().await.unwrap(), AppEvent::Data(f) if f.stream_id == 2 && f.payload == b"second")
                );
                assert!(
                    matches!(session.next_event().await.unwrap(), AppEvent::Control(m) if m == reset)
                );
                assert!(
                    matches!(session.next_event().await.unwrap(), AppEvent::Control(m) if m == health())
                );
                assert!(matches!(
                    session.send(1, b"closed").await,
                    Err(SdkError::Closed)
                ));
                assert!(matches!(
                    session.send(2, b"reset").await,
                    Err(SdkError::Closed)
                ));
                session.send(u32::MAX, b"accepted").await.unwrap();
            });
        }

        #[test]
        fn partial_header_and_body_survive_cancelled_event_reads() {
            futures_executor::block_on(async {
                let (reader, mut host) = tokio_app::io::duplex(4096);
                let mut session = session(reader, tokio_app::io::sink());
                let encoded = data(1, b"abcdefgh");
                let mut cx = Context::from_waker(Waker::noop());
                host.write_all(&encoded[..5]).await.unwrap();
                {
                    let mut read = pin!(session.next_event());
                    assert!(matches!(read.as_mut().poll(&mut cx), Poll::Pending));
                }
                host.write_all(&encoded[5..15]).await.unwrap();
                {
                    let mut read = pin!(session.recv_control());
                    assert!(matches!(read.as_mut().poll(&mut cx), Poll::Pending));
                }
                host.write_all(&encoded[15..]).await.unwrap();
                host.write_all(&control(health())).await.unwrap();
                assert!(
                    matches!(session.next_event().await.unwrap(), AppEvent::Data(f) if f.payload == b"abcdefgh")
                );
                assert!(
                    matches!(session.next_event().await.unwrap(), AppEvent::Control(m) if m == health())
                );
            });
        }

        struct PausingWriter {
            bytes: Vec<u8>,
            stage: u8,
        }
        impl AsyncWrite for PausingWriter {
            fn poll_write(
                mut self: Pin<&mut Self>,
                _cx: &mut Context<'_>,
                bytes: &[u8],
            ) -> Poll<std::io::Result<usize>> {
                match self.stage {
                    0 => {
                        self.stage = 1;
                        let count = bytes.len().min(5);
                        self.bytes.extend_from_slice(&bytes[..count]);
                        Poll::Ready(Ok(count))
                    }
                    1 => {
                        self.stage = 2;
                        Poll::Pending
                    }
                    _ => {
                        self.bytes.extend_from_slice(bytes);
                        Poll::Ready(Ok(bytes.len()))
                    }
                }
            }
            fn poll_flush(
                mut self: Pin<&mut Self>,
                _cx: &mut Context<'_>,
            ) -> Poll<std::io::Result<()>> {
                if self.stage == 2 {
                    self.stage = 3;
                    Poll::Pending
                } else {
                    Poll::Ready(Ok(()))
                }
            }
            fn poll_shutdown(
                self: Pin<&mut Self>,
                _cx: &mut Context<'_>,
            ) -> Poll<std::io::Result<()>> {
                Poll::Ready(Ok(()))
            }
        }

        #[test]
        fn partial_write_and_flush_resume_before_read_without_replay() {
            futures_executor::block_on(async {
                let (reader, mut host) = tokio_app::io::duplex(4096);
                let mut session = session(
                    reader,
                    PausingWriter {
                        bytes: Vec::new(),
                        stage: 0,
                    },
                );
                let mut cx = Context::from_waker(Waker::noop());
                {
                    let mut send = pin!(session.send(1, b"first"));
                    assert!(matches!(send.as_mut().poll(&mut cx), Poll::Pending));
                }
                assert_eq!(session.writer.bytes.len(), 5);
                host.write_all(&control(health())).await.unwrap();
                {
                    let mut read = pin!(session.next_event());
                    assert!(matches!(read.as_mut().poll(&mut cx), Poll::Pending));
                }
                assert_eq!(session.writer.bytes, data(1, b"first"));
                assert!(
                    matches!(session.next_event().await.unwrap(), AppEvent::Control(m) if m == health())
                );
                session.send(2, b"second").await.unwrap();
                assert_eq!(
                    session.writer.bytes,
                    [data(1, b"first"), data(2, b"second")].concat()
                );
            });
        }

        #[test]
        fn canceled_correlated_operation_closes_session() {
            futures_executor::block_on(async {
                let (reader, _host) = tokio_app::io::duplex(4096);
                let mut session = session(reader, tokio_app::io::sink());
                {
                    let mut open = pin!(session.open(AppService::Sam));
                    assert!(matches!(
                        open.as_mut().poll(&mut Context::from_waker(Waker::noop())),
                        Poll::Pending
                    ));
                }
                assert!(matches!(session.next_event().await, Err(SdkError::Closed)));
                assert!(matches!(
                    session.send(1, b"not sent").await,
                    Err(SdkError::Closed)
                ));
            });
        }

        fn stop_after_polls(
            reason: StopReason,
            mut remaining: usize,
        ) -> impl Future<Output = StopReason> {
            poll_fn(move |cx| {
                if remaining != 0 {
                    remaining -= 1;
                    cx.waker().wake_by_ref();
                    Poll::Pending
                } else {
                    Poll::Ready(reason)
                }
            })
        }

        #[test]
        fn typed_stop_preserves_frames_and_closes_ambiguous_mutation() {
            futures_executor::block_on(async {
                let (reader, mut host) = tokio_app::io::duplex(4096);
                let mut session = session(
                    reader,
                    PausingWriter {
                        bytes: Vec::new(),
                        stage: 0,
                    },
                );
                assert!(matches!(
                    session
                        .send_until(1, b"never", std::future::ready(StopReason::Cancelled))
                        .await,
                    Err(OperationError::Stopped {
                        reason: StopReason::Cancelled,
                        disposition: StopDisposition::NotStarted,
                    })
                ));
                assert!(session.writer.bytes.is_empty());
                assert!(matches!(
                    session
                        .send_until(1, b"first", stop_after_polls(StopReason::Deadline, 2))
                        .await,
                    Err(OperationError::Stopped {
                        reason: StopReason::Deadline,
                        disposition: StopDisposition::SendPending,
                    })
                ));
                assert_eq!(session.writer.bytes.len(), 5);
                let encoded = data(1, b"response");
                host.write_all(&encoded[..5]).await.unwrap();
                assert!(matches!(
                    session
                        .next_event_until(stop_after_polls(StopReason::Cancelled, 1))
                        .await,
                    Err(OperationError::Stopped {
                        reason: StopReason::Cancelled,
                        disposition: StopDisposition::Resumable,
                    })
                ));
                assert_eq!(session.writer.bytes, data(1, b"first"));
                host.write_all(&encoded[5..]).await.unwrap();
                assert!(matches!(
                    session
                        .next_event_until(std::future::pending())
                        .await
                        .unwrap(),
                    AppEvent::Data(f) if f.payload == b"response"
                ));
                assert!(matches!(
                    session
                        .open_until(AppService::Sam, std::future::ready(StopReason::Deadline))
                        .await,
                    Err(OperationError::Stopped {
                        reason: StopReason::Deadline,
                        disposition: StopDisposition::NotStarted,
                    })
                ));
                assert!(matches!(
                    session
                        .open_until(AppService::Sam, stop_after_polls(StopReason::Cancelled, 1))
                        .await,
                    Err(OperationError::Stopped {
                        reason: StopReason::Cancelled,
                        disposition: StopDisposition::Terminal,
                    })
                ));
                let before = session.writer.bytes.len();
                assert!(matches!(
                    session.open(AppService::Sam).await,
                    Err(SdkError::Closed)
                ));
                assert_eq!(session.writer.bytes.len(), before);
            });
        }

        #[test]
        fn queue_bounds_and_invalid_wire_are_terminal() {
            futures_executor::block_on(async {
                let mut bounded = session(tokio_app::io::empty(), tokio_app::io::sink());
                for _ in 0..MAX_PENDING_CONTROLS {
                    bounded.queue_event(AppEvent::Control(health())).unwrap();
                }
                for _ in 0..MAX_PENDING_FRAMES {
                    bounded
                        .queue_event(AppEvent::Data(Frame {
                            kind: FrameKind::Data,
                            stream_id: 1,
                            payload: vec![0; MAX_FRAME_PAYLOAD_BYTES],
                        }))
                        .unwrap();
                }
                assert!(matches!(
                    bounded.queue_event(AppEvent::Control(health())),
                    Err(SdkError::StreamLimit)
                ));
                assert!(matches!(bounded.next_event().await, Err(SdkError::Closed)));

                for wire in [
                    data(99, b"unknown"),
                    data(1, b"truncated")[..15].to_vec(),
                    {
                        let mut frame = data(1, b"");
                        frame[8..12]
                            .copy_from_slice(&((MAX_FRAME_PAYLOAD_BYTES + 1) as u32).to_be_bytes());
                        frame
                    },
                ] {
                    let (reader, mut host) = tokio_app::io::duplex(4096);
                    host.write_all(&wire).await.unwrap();
                    drop(host);
                    let mut session = session(reader, tokio_app::io::sink());
                    assert!(session.next_event().await.is_err());
                    assert!(matches!(session.next_event().await, Err(SdkError::Closed)));
                }
            });
        }
    }
}

#[cfg(feature = "tokio-adapter")]
pub use tokio_session::{AppEvent, Error, OperationError, Session, StopDisposition, StopReason};

#[cfg(all(test, feature = "tokio-adapter"))]
mod tests {
    use super::*;
    use i2pr_app_proto::{
        AppRequestOutcome, AppToHostMessage, Capability, Frame, FrameKind, Handshake,
        HostToAppMessage, RequestId, Role, decode_app_to_host_control, encode_host_to_app_control,
    };
    use tokio_app::io::{AsyncReadExt, AsyncWriteExt};

    async fn read_frame<T: AsyncReadExt + Unpin>(io: &mut T) -> Frame {
        let mut header = [0_u8; 12];
        io.read_exact(&mut header).await.unwrap();
        let len = u32::from_be_bytes(header[8..12].try_into().unwrap()) as usize;
        let mut bytes = header.to_vec();
        bytes.resize(12 + len, 0);
        io.read_exact(&mut bytes[12..]).await.unwrap();
        Frame::decode(&bytes).unwrap().0
    }

    async fn write_control<T: AsyncWriteExt + Unpin>(io: &mut T, message: HostToAppMessage) {
        let payload = encode_host_to_app_control(&message).unwrap();
        let frame = Frame {
            kind: FrameKind::Control,
            stream_id: 0,
            payload,
        }
        .encode()
        .unwrap();
        io.write_all(&frame).await.unwrap();
    }

    #[test]
    fn generic_session_uses_versioned_hello_and_logical_streams() {
        futures_executor::block_on(async {
            let (app, mut host) = tokio_app::io::duplex(4096);
            let (reader, writer) = tokio_app::io::split(app);
            let server = std::thread::spawn(move || {
                futures_executor::block_on(async move {
                    let mut greeting = [0; 9];
                    host.read_exact(&mut greeting).await.unwrap();
                    let decoded = Handshake::decode(&greeting).unwrap();
                    assert_eq!(decoded.role, Role::Application);
                    let hello = read_frame(&mut host).await;
                    let AppToHostMessage::Hello {
                        request_id,
                        protocol_minor,
                        ..
                    } = decode_app_to_host_control(&hello.payload).unwrap()
                    else {
                        panic!("hello expected")
                    };
                    assert_eq!(protocol_minor, i2pr_app_proto::PROTOCOL_MINOR);
                    write_control(
                        &mut host,
                        HostToAppMessage::Reply {
                            request_id,
                            outcome: AppRequestOutcome::Succeeded,
                        },
                    )
                    .await;
                    write_control(
                        &mut host,
                        HostToAppMessage::Capabilities {
                            capabilities: vec![Capability::Sam],
                        },
                    )
                    .await;
                    let open = read_frame(&mut host).await;
                    let AppToHostMessage::Open {
                        request_id,
                        stream_id,
                        ..
                    } = decode_app_to_host_control(&open.payload).unwrap()
                    else {
                        panic!("open expected")
                    };
                    write_control(
                        &mut host,
                        HostToAppMessage::Health {
                            state: "ready".into(),
                            detail: None,
                        },
                    )
                    .await;
                    write_control(
                        &mut host,
                        HostToAppMessage::Reply {
                            request_id,
                            outcome: AppRequestOutcome::Succeeded,
                        },
                    )
                    .await;
                    let data = Frame {
                        kind: FrameKind::Data,
                        stream_id,
                        payload: b"reply".to_vec(),
                    }
                    .encode()
                    .unwrap();
                    host.write_all(&data).await.unwrap();
                    let request = read_frame(&mut host).await;
                    assert_eq!(request.kind, FrameKind::Data);
                    assert_eq!(request.payload, b"request");
                    let close = read_frame(&mut host).await;
                    assert!(
                        matches!(decode_app_to_host_control(&close.payload).unwrap(), AppToHostMessage::Close { stream_id: id } if id == stream_id)
                    );
                })
            });
            let app_id = i2pr_app_proto::AppId::parse("sdk.fixture").unwrap();
            let mut session = Session::connect(reader, writer, app_id, "1".into())
                .await
                .unwrap();
            let stream = session.open(i2pr_app_proto::AppService::Sam).await.unwrap();
            assert!(
                matches!(session.recv_control().await.unwrap(), HostToAppMessage::Health { state, .. } if state == "ready")
            );
            session.send(stream, b"request").await.unwrap();
            let frame = session.receive().await.unwrap();
            assert_eq!(frame.stream_id, stream);
            assert_eq!(frame.payload, b"reply");
            session.close_stream(stream).await.unwrap();
            server.join().unwrap();
        });
    }

    #[test]
    fn request_ids_are_nonzero_and_typed() {
        assert!(RequestId::new(1).is_ok());
    }
}
