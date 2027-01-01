use super::ipv4::Ipv4Address;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RouteError {
    CapacityReached,
    InvalidRoute,
    NotFound,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ipv4Route {
    pub destination: Ipv4Address,
    pub mask: Ipv4Address,
    pub gateway: Ipv4Address,
    pub interface_id: u32,
    pub metric: u16,
}

pub struct Ipv4RoutingTable<const LIMIT: usize> {
    routes: [Option<Ipv4Route>; LIMIT],
}

impl<const LIMIT: usize> Ipv4RoutingTable<LIMIT> {
    pub const fn new() -> Self {
        Self {
            routes: [None; LIMIT],
        }
    }

    pub fn add(&mut self, route: Ipv4Route) -> Result<(), RouteError> {
        if route.interface_id == 0 {
            return Err(RouteError::InvalidRoute);
        }
        if let Some(existing) = self
            .routes
            .iter_mut()
            .flatten()
            .find(|entry| entry.destination == route.destination && entry.mask == route.mask)
        {
            *existing = route;
            return Ok(());
        }
        let slot = self
            .routes
            .iter()
            .position(Option::is_none)
            .ok_or(RouteError::CapacityReached)?;
        self.routes[slot] = Some(route);
        Ok(())
    }

    pub fn remove(
        &mut self,
        destination: Ipv4Address,
        mask: Ipv4Address,
    ) -> Result<(), RouteError> {
        let slot = self
            .routes
            .iter()
            .position(|route| {
                route.is_some_and(|route| route.destination == destination && route.mask == mask)
            })
            .ok_or(RouteError::NotFound)?;
        self.routes[slot] = None;
        Ok(())
    }

    pub fn select(&self, destination: Ipv4Address) -> Option<Ipv4Route> {
        self.routes
            .iter()
            .flatten()
            .filter(|route| destination.same_subnet(route.destination, route.mask))
            .min_by_key(|route| route.metric)
            .copied()
    }

    pub fn routes(&self) -> impl Iterator<Item = Ipv4Route> + '_ {
        self.routes.iter().flatten().copied()
    }
}

impl<const LIMIT: usize> Default for Ipv4RoutingTable<LIMIT> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_selection_uses_longest_matching_prefix_and_metric() {
        let mut table = Ipv4RoutingTable::<4>::new();
        table
            .add(Ipv4Route {
                destination: Ipv4Address::new(0, 0, 0, 0),
                mask: Ipv4Address::new(0, 0, 0, 0),
                gateway: Ipv4Address::new(192, 168, 1, 1),
                interface_id: 1,
                metric: 100,
            })
            .unwrap();
        table
            .add(Ipv4Route {
                destination: Ipv4Address::new(192, 168, 1, 0),
                mask: Ipv4Address::new(255, 255, 255, 0),
                gateway: Ipv4Address::new(192, 168, 1, 1),
                interface_id: 1,
                metric: 10,
            })
            .unwrap();
        assert_eq!(
            table
                .select(Ipv4Address::new(192, 168, 1, 42))
                .unwrap()
                .metric,
            10
        );
    }
}
