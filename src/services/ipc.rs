use super::ServiceId;

pub const MAX_IPC_PAYLOAD: usize = 64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IpcError {
    InvalidService,
    DuplicateEndpoint,
    EndpointCapacityReached,
    QueueCapacityReached,
    PayloadTooLarge,
    SenderNotAllowed,
    SequenceExhausted,
    InvalidMessage,
    Disconnected,
    TimeoutUnsupported,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct IpcDiagnostics {
    pub sent: u64,
    pub received: u64,
    pub rejected: u64,
    pub disconnected: u64,
    pub overflowed: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IpcMessage {
    sequence: u64,
    sender: ServiceId,
    destination: ServiceId,
    kind: u16,
    payload: [u8; MAX_IPC_PAYLOAD],
    payload_len: u8,
}

impl IpcMessage {
    pub const fn sequence(&self) -> u64 {
        self.sequence
    }

    pub const fn sender(&self) -> ServiceId {
        self.sender
    }

    pub const fn destination(&self) -> ServiceId {
        self.destination
    }

    pub const fn kind(&self) -> u16 {
        self.kind
    }

    pub fn payload(&self) -> &[u8] {
        &self.payload[..self.payload_len as usize]
    }
}

#[derive(Clone, Copy)]
struct Endpoint {
    service: ServiceId,
    allowed_senders: &'static [ServiceId],
}

pub struct IpcBroker<const ENDPOINTS: usize, const QUEUE: usize> {
    endpoints: [Option<Endpoint>; ENDPOINTS],
    endpoint_count: usize,
    messages: [Option<IpcMessage>; QUEUE],
    next_sequence: u64,
    diagnostics: IpcDiagnostics,
}

impl<const ENDPOINTS: usize, const QUEUE: usize> IpcBroker<ENDPOINTS, QUEUE> {
    pub const fn new() -> Self {
        Self {
            endpoints: [None; ENDPOINTS],
            endpoint_count: 0,
            messages: [None; QUEUE],
            next_sequence: 1,
            diagnostics: IpcDiagnostics {
                sent: 0,
                received: 0,
                rejected: 0,
                disconnected: 0,
                overflowed: 0,
            },
        }
    }

    pub fn register_endpoint(
        &mut self,
        service: ServiceId,
        allowed_senders: &'static [ServiceId],
    ) -> Result<(), IpcError> {
        if self.endpoint(service).is_some() {
            return Err(IpcError::DuplicateEndpoint);
        }
        if self.endpoint_count == ENDPOINTS {
            return Err(IpcError::EndpointCapacityReached);
        }
        self.endpoints[self.endpoint_count] = Some(Endpoint {
            service,
            allowed_senders,
        });
        self.endpoint_count += 1;
        Ok(())
    }

    pub fn send(
        &mut self,
        sender: ServiceId,
        destination: ServiceId,
        kind: u16,
        payload: &[u8],
    ) -> Result<u64, IpcError> {
        if kind == 0 {
            self.diagnostics.rejected = self.diagnostics.rejected.saturating_add(1);
            return Err(IpcError::InvalidMessage);
        }
        if payload.len() > MAX_IPC_PAYLOAD {
            self.diagnostics.rejected = self.diagnostics.rejected.saturating_add(1);
            return Err(IpcError::PayloadTooLarge);
        }
        if self.endpoint(sender).is_none() {
            return Err(IpcError::InvalidService);
        }
        let endpoint = self.endpoint(destination).ok_or(IpcError::InvalidService)?;
        if !endpoint.allowed_senders.contains(&sender) {
            return Err(IpcError::SenderNotAllowed);
        }
        let slot = self
            .messages
            .iter()
            .position(Option::is_none)
            .ok_or_else(|| {
                self.diagnostics.overflowed = self.diagnostics.overflowed.saturating_add(1);
                IpcError::QueueCapacityReached
            })?;
        let sequence = self.next_sequence;
        self.next_sequence = self
            .next_sequence
            .checked_add(1)
            .ok_or(IpcError::SequenceExhausted)?;
        let mut bytes = [0; MAX_IPC_PAYLOAD];
        bytes[..payload.len()].copy_from_slice(payload);
        self.messages[slot] = Some(IpcMessage {
            sequence,
            sender,
            destination,
            kind,
            payload: bytes,
            payload_len: payload.len() as u8,
        });
        self.diagnostics.sent = self.diagnostics.sent.saturating_add(1);
        Ok(sequence)
    }

    pub fn receive(&mut self, receiver: ServiceId) -> Result<Option<IpcMessage>, IpcError> {
        if self.endpoint(receiver).is_none() {
            return Err(IpcError::InvalidService);
        }
        let next = self
            .messages
            .iter()
            .enumerate()
            .filter_map(|(index, message)| {
                message
                    .filter(|message| message.destination == receiver)
                    .map(|message| (index, message.sequence))
            })
            .min_by_key(|(_, sequence)| *sequence)
            .map(|(index, _)| index);
        if let Some(index) = next {
            let message = self.messages[index].take();
            if message.is_some() {
                self.diagnostics.received = self.diagnostics.received.saturating_add(1);
            }
            Ok(message)
        } else {
            Ok(None)
        }
    }

    pub fn queued(&self) -> usize {
        self.messages.iter().flatten().count()
    }

    pub fn queued_for(&self, receiver: ServiceId) -> usize {
        self.messages
            .iter()
            .flatten()
            .filter(|message| message.destination == receiver)
            .count()
    }

    pub fn diagnostics(&self) -> IpcDiagnostics {
        self.diagnostics
    }

    pub fn disconnect(&mut self, service: ServiceId) -> Result<(), IpcError> {
        let index = self.endpoints[..self.endpoint_count]
            .iter()
            .position(|endpoint| endpoint.is_some_and(|endpoint| endpoint.service == service))
            .ok_or(IpcError::InvalidService)?;
        self.endpoints[index] = None;
        let mut remaining = 0usize;
        for endpoint_index in 0..ENDPOINTS {
            if let Some(endpoint) = self.endpoints[endpoint_index] {
                self.endpoints[remaining] = Some(endpoint);
                remaining += 1;
            }
        }
        for endpoint_index in remaining..ENDPOINTS {
            self.endpoints[endpoint_index] = None;
        }
        self.endpoint_count = remaining;
        for message in &mut self.messages {
            if message
                .is_some_and(|message| message.sender == service || message.destination == service)
            {
                *message = None;
                self.diagnostics.disconnected = self.diagnostics.disconnected.saturating_add(1);
            }
        }
        Ok(())
    }

    fn endpoint(&self, service: ServiceId) -> Option<Endpoint> {
        self.endpoints[..self.endpoint_count]
            .iter()
            .flatten()
            .find(|endpoint| endpoint.service == service)
            .copied()
    }
}

impl<const ENDPOINTS: usize, const QUEUE: usize> Default for IpcBroker<ENDPOINTS, QUEUE> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: ServiceId = ServiceId::new(1).unwrap();
    const TARGET: ServiceId = ServiceId::new(2).unwrap();
    const OTHER: ServiceId = ServiceId::new(3).unwrap();
    static SOURCE_ALLOWED: &[ServiceId] = &[SOURCE];
    static NO_SENDERS: &[ServiceId] = &[];

    #[test]
    fn ipc_routes_bounded_messages_to_the_authorized_service() {
        let mut broker = IpcBroker::<3, 2>::new();
        broker.register_endpoint(SOURCE, NO_SENDERS).unwrap();
        broker.register_endpoint(TARGET, SOURCE_ALLOWED).unwrap();
        broker.register_endpoint(OTHER, NO_SENDERS).unwrap();
        assert_eq!(
            broker.send(OTHER, TARGET, 7, b"no"),
            Err(IpcError::SenderNotAllowed)
        );
        assert_eq!(broker.send(SOURCE, TARGET, 7, b"request"), Ok(1));
        let message = broker.receive(TARGET).unwrap().unwrap();
        assert_eq!(message.sender(), SOURCE);
        assert_eq!(message.kind(), 7);
        assert_eq!(message.payload(), b"request");
        assert_eq!(broker.queued(), 0);
    }

    #[test]
    fn ipc_reports_queue_and_payload_limits() {
        let mut broker = IpcBroker::<2, 1>::new();
        broker.register_endpoint(SOURCE, NO_SENDERS).unwrap();
        broker.register_endpoint(TARGET, SOURCE_ALLOWED).unwrap();
        assert_eq!(
            broker.send(SOURCE, TARGET, 1, &[0; MAX_IPC_PAYLOAD + 1]),
            Err(IpcError::PayloadTooLarge)
        );
        broker.send(SOURCE, TARGET, 1, b"one").unwrap();
        assert_eq!(
            broker.send(SOURCE, TARGET, 2, b"two"),
            Err(IpcError::QueueCapacityReached)
        );
        assert_eq!(broker.diagnostics().overflowed, 1);
    }

    #[test]
    fn ipc_rejects_invalid_messages_and_drops_disconnected_queues() {
        let mut broker = IpcBroker::<2, 2>::new();
        broker.register_endpoint(SOURCE, NO_SENDERS).unwrap();
        broker.register_endpoint(TARGET, SOURCE_ALLOWED).unwrap();
        assert_eq!(
            broker.send(SOURCE, TARGET, 0, b"bad"),
            Err(IpcError::InvalidMessage)
        );
        broker.send(SOURCE, TARGET, 1, b"pending").unwrap();
        broker.disconnect(TARGET).unwrap();
        assert_eq!(broker.queued(), 0);
        assert_eq!(
            broker.send(SOURCE, TARGET, 1, b"x"),
            Err(IpcError::InvalidService)
        );
    }
}
