# Nefertiti Project Restrictions & Known Issues

## 1. Local mDNS Agent Discovery on Windows (Go `zeroconf`)

**Status**: Active Restriction / Working as Intended (via Fallbacks)

### The Issue
The Agent-to-Agent (A2A) network is meticulously designed with a "zero-hardcoding" principle, allowing the Coordinator, Authenticator, and specialized Subagents (Mustafa, Infrastructure, Security) to dynamically and securely find each other using mDNS (`_a2a._tcp.local.`).

However, when running the Go-based agent binaries locally on a Windows machine for development, the mDNS discovery step (specifically `zeroconf.Browse`) will encounter a 5-second timeout and fail to find any local agents. 

### Technical Cause
The Go ecosystem standard library used across the agent binaries (`github.com/grandcat/zeroconf`) utilizes Go's standard `net` package abstractions for UDP multicasting. On Windows, the OS networking stack proactively drops UDP `5353` multicast packets sent over the loopback interface (`127.0.0.1`) unless very specific OS-level socket configuration (`IP_MULTICAST_LOOP`) is manually injected. The Go abstraction filters out the loopback interface by default, causing the packets to be dropped locally.

*(Note: The `a2a.rs` Rust backend successfully discovers the agents on Windows because its underlying `mdns-sd` crate invokes these low-level socket hooks to enforce loopback support).*

### The Configurable Workaround
To maintain the integrity of the design without requiring any hardcoded URLs or modifying the underlying A2A interface, the following mechanism is implemented:

1. **Configurable Fallbacks**: The components (like `Coordinator`) will first attempt to dynamically browse via mDNS. When it times out on Windows, it falls back to the local URLs specified in `agents/config.yaml`.
2. **Aggressive URL Caching**: To prevent the 5-second `zeroconf` routing penalty from degrading the chat experience on every single A2A message, the Coordinator aggressively caches the subagent URLs after the first connection. If mDNS is skipped entirely via the `config.yaml`, the routing operates instantly. 

**Deployment Note**: When these Go agents are deployed to a production macOS server, a Docker swarm, or a Linux environment, their native OS networking bridges will route loopback multicast gracefully, allowing true Dynamic Discovery to function instantly without relying on `config.yaml` overrides at all.
