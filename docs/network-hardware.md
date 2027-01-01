# NepOS Network Hardware Compatibility

## Status definitions

- **Implemented and tested:** register-level driver, device test, and packet test evidence exist.
- **Implemented but untested on physical hardware:** implementation exists but no physical-device run is available.
- **Architecture prepared:** PCI/device identity or configuration interface exists, but no register-level driver is implemented.
- **Unsupported:** no compatible chipset or protocol implementation exists.

## PCI Ethernet identification

The hardware registry identifies PCI class `02` network devices and vendor classes:

| Vendor/chipset | Status | Evidence |
|---|---|---|
| Intel | Architecture prepared | PCI vendor `8086` network-class identification only |
| Realtek | Architecture prepared | PCI vendor `10ec` network-class identification only |
| AMD-related | Architecture prepared | PCI vendor `1022` network-class identification only |
| Virtio-net | Architecture prepared | PCI vendor `1af4` network-class identification only |
| Other Ethernet PCI | Architecture prepared | Generic PCI class/subclass `02/00` identification |
| Unknown wireless PCI | Architecture prepared | Generic PCI class/subclass `02/80` identification |

No Intel, Realtek, AMD, Virtio, or generic controller transmit/receive/register implementation is claimed.

## Jandy, Ruijie, and Reyee

- Jandy: Unsupported. No exact Jandy chipset, PCI/Vendor ID, or wireless protocol implementation was present in the repository or available hardware evidence.
- Ruijie: Architecture prepared. Ruijie may refer to an access point/router or a separately branded network adapter. Network configuration and DHCP/DNS/routing interfaces exist, but no Ruijie product model or adapter chipset driver is implemented.
- Reyee: Architecture prepared. Wi-Fi and Ethernet product families are distinct and require actual chipset and protocol evidence. No Reyee Wi-Fi/AP driver or WPA implementation exists.

## RJ45 and link capabilities

The `EthernetLinkStatus` interface represents controller-reported cable status, 10/100/1000/2500/5000/10000 Mbps speed, half/full duplex, auto-negotiation state, and MTU. No RJ45 connector or generic link status is inferred as a hardware capability. A controller driver must supply these values.

## Testing limitations

No QEMU, physical RJ45 adapter, wireless hardware, Jandy, Ruijie, or Reyee device was available in this environment. Synthetic PCI identity tests only verify classification. Loopback packet tests do not demonstrate physical connectivity or internet access.
