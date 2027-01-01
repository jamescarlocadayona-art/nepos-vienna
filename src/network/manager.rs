use super::device::{LinkState, NetworkDevice, NetworkDeviceError, NetworkDeviceInfo};
use super::ipv4::Ipv4Address;
use super::routing::{Ipv4Route, Ipv4RoutingTable};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NetworkManagerError {
    DeviceCapacityReached,
    DeviceNotFound,
    Device(NetworkDeviceError),
    Route,
}

impl From<NetworkDeviceError> for NetworkManagerError {
    fn from(error: NetworkDeviceError) -> Self {
        Self::Device(error)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NetworkInterfaceStatus {
    pub id: u32,
    pub info: NetworkDeviceInfo,
}

pub struct NetworkManager<const DEVICES: usize, const ROUTES: usize> {
    devices: [Option<(u32, &'static mut dyn NetworkDevice)>; DEVICES],
    device_count: usize,
    next_id: u32,
    routes: Ipv4RoutingTable<ROUTES>,
}

impl<const DEVICES: usize, const ROUTES: usize> NetworkManager<DEVICES, ROUTES> {
    pub const fn new() -> Self {
        Self {
            devices: [const { None }; DEVICES],
            device_count: 0,
            next_id: 1,
            routes: Ipv4RoutingTable::new(),
        }
    }

    pub fn register(
        &mut self,
        device: &'static mut dyn NetworkDevice,
    ) -> Result<NetworkInterfaceStatus, NetworkManagerError> {
        if self.device_count == DEVICES {
            return Err(NetworkManagerError::DeviceCapacityReached);
        }
        let info = device.identify()?;
        let id = self.next_id;
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or(NetworkManagerError::DeviceCapacityReached)?;
        self.devices[self.device_count] = Some((id, device));
        self.device_count += 1;
        Ok(NetworkInterfaceStatus { id, info })
    }

    pub fn initialize(&mut self, id: u32) -> Result<(), NetworkManagerError> {
        let device = self
            .device_mut(id)
            .ok_or(NetworkManagerError::DeviceNotFound)?;
        (*device).initialize()?;
        Ok(())
    }

    pub fn transmit(&mut self, id: u32, frame: &[u8]) -> Result<(), NetworkManagerError> {
        let device = self
            .device_mut(id)
            .ok_or(NetworkManagerError::DeviceNotFound)?;
        (*device).transmit(frame)?;
        Ok(())
    }

    pub fn receive(&mut self, id: u32, output: &mut [u8]) -> Result<usize, NetworkManagerError> {
        let device = self
            .device_mut(id)
            .ok_or(NetworkManagerError::DeviceNotFound)?;
        Ok((*device).receive(output)?)
    }

    pub fn status(
        &mut self,
        id: u32,
    ) -> Result<(NetworkDeviceInfo, LinkState), NetworkManagerError> {
        let device = self
            .device_mut(id)
            .ok_or(NetworkManagerError::DeviceNotFound)?;
        let info = (*device).identify()?;
        let link = (*device).poll_status()?;
        Ok((info, link))
    }

    pub fn add_route(&mut self, route: Ipv4Route) -> Result<(), NetworkManagerError> {
        self.routes
            .add(route)
            .map_err(|_| NetworkManagerError::Route)
    }

    pub fn select_route(&self, destination: Ipv4Address) -> Option<Ipv4Route> {
        self.routes.select(destination)
    }

    fn device_mut(&mut self, id: u32) -> Option<&mut &'static mut dyn NetworkDevice> {
        self.devices[..self.device_count]
            .iter_mut()
            .flatten()
            .find(|(device_id, _)| *device_id == id)
            .map(|(_, device)| device)
    }
}

impl<const DEVICES: usize, const ROUTES: usize> Default for NetworkManager<DEVICES, ROUTES> {
    fn default() -> Self {
        Self::new()
    }
}
