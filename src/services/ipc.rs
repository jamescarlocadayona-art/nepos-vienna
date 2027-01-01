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
}

impl<const ENDPOINTS: usize, const QUEUE: usize> IpcBroker<ENDPOINTS, QUEUE> {
    pub const fn new() -> Self {
        Self {
            endpoints: [None; ENDPOINTS],
            endpoint_count: 0,
            messages: [None; QUEUE],
            next_sequence: 1,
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
        if payload.len() > MAX_IPC_PAYLOAD {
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
            .ok_or(IpcError::QueueCapacityReached)?;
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
        Ok(next.and_then(|index| self.messages[index].take()))
    }

    pub fn queued(&self) -> usize {
        self.messages.iter().flatten().count()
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
    }
}
