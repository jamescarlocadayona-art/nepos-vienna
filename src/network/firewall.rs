use super::{ipv4::Ipv4Address, socket::SocketAddress};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirewallDirection {
    Inbound,
    Outbound,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirewallAction {
    Allow,
    Deny,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FirewallRule {
    pub direction: FirewallDirection,
    pub action: FirewallAction,
    pub source: Option<Ipv4Address>,
    pub destination_port: Option<u16>,
}

pub struct FirewallTable<const LIMIT: usize> {
    rules: [Option<FirewallRule>; LIMIT],
    default_action: FirewallAction,
}

impl<const LIMIT: usize> FirewallTable<LIMIT> {
    pub const fn new(default_action: FirewallAction) -> Self {
        Self {
            rules: [None; LIMIT],
            default_action,
        }
    }

    pub fn add(&mut self, rule: FirewallRule) -> Result<(), ()> {
        let slot = self.rules.iter().position(Option::is_none).ok_or(())?;
        self.rules[slot] = Some(rule);
        Ok(())
    }

    pub fn clear(&mut self) {
        self.rules = [None; LIMIT];
    }

    pub fn enabled_decide(
        &self,
        enabled: bool,
        direction: FirewallDirection,
        address: SocketAddress,
        protocol_port: u16,
    ) -> FirewallAction {
        if !enabled {
            FirewallAction::Allow
        } else {
            self.decide(direction, address, protocol_port)
        }
    }

    pub fn remove(&mut self, index: usize) -> bool {
        if index >= LIMIT {
            return false;
        }
        if self.rules[index].is_none() {
            false
        } else {
            self.rules[index] = None;
            true
        }
    }

    pub fn rules(&self) -> impl Iterator<Item = FirewallRule> + '_ {
        self.rules.iter().flatten().copied()
    }

    pub fn decide(
        &self,
        direction: FirewallDirection,
        address: SocketAddress,
        protocol_port: u16,
    ) -> FirewallAction {
        for rule in self.rules.iter().flatten() {
            if rule.direction != direction {
                continue;
            }
            if rule.source.is_some_and(|source| source != address.address) {
                continue;
            }
            if rule
                .destination_port
                .is_some_and(|port| port != protocol_port)
            {
                continue;
            }
            return rule.action;
        }
        self.default_action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firewall_filters_by_direction_source_and_port() {
        let mut firewall = FirewallTable::<4>::new(FirewallAction::Allow);
        firewall
            .add(FirewallRule {
                direction: FirewallDirection::Inbound,
                action: FirewallAction::Deny,
                source: Some(Ipv4Address::new(10, 0, 0, 5)),
                destination_port: Some(22),
            })
            .unwrap();
        assert_eq!(
            firewall.decide(
                FirewallDirection::Inbound,
                SocketAddress::new(Ipv4Address::new(10, 0, 0, 5), 1234),
                22
            ),
            FirewallAction::Deny
        );
        assert_eq!(
            firewall.decide(
                FirewallDirection::Inbound,
                SocketAddress::new(Ipv4Address::new(10, 0, 0, 6), 1234),
                22
            ),
            FirewallAction::Allow
        );
    }
}
