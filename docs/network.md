# NepOS Network Stack

## Implemented foundations

- MAC, Ethernet frame, EtherType, Ethernet broadcast/multicast validation.
- IPv4 and IPv6 header parsing and address structures.
- ARP request/reply parsing, encoding, bounded cache, and expiration.
- ICMP echo/error header parsing.
- UDP header encoding/parsing and bounded socket metadata.
- TCP header parsing and core state transitions.
- Loopback network-device implementation with bounded transmit/receive queue.
- Network device and network manager interfaces.
- IPv4 routing table with interface-based route selection.
- DHCP lease state and renewal/expiration state machine.
- DNS header parsing and bounded DNS cache.
- Socket table for UDP/TCP creation, bind, connect, close, and address lookup.
- Basic firewall direction/source/port rule table.

## Not implemented

- No physical Ethernet, Wi-Fi, USB-network, or virtual NIC driver.
- No interrupt-driven NIC reception or DMA.
- No TCP sequence/retransmission/receive/send-buffer implementation.
- No IPv4 fragmentation/reassembly or IPv6 neighbor discovery.
- No UDP checksum calculation with pseudo-header, even though UDP parsing is available.
- No DHCP wire packet encode/decode.
- No DNS wire query/response record parsing beyond headers and a local cache.
- No encrypted DNS or Wi-Fi/WPA support.
- No kernel socket syscall bridge, process-bound file descriptors, or application runtime integration.
- No internet connectivity claim. Only loopback and protocol data structures have executable tests.
