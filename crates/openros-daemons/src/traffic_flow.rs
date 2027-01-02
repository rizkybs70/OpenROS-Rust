//! Native pure-Rust NetFlow v5 / NetFlow v9 (RFC 3954) / IPFIX v10 (RFC 7011)
//! Traffic Flow exporter daemon for OpenROS-Rust (`/ip traffic-flow`).
//!
//! - Enables kernel conntrack byte/packet accounting (`/proc/sys/net/netfilter/nf_conntrack_acct`).
//! - Polls `/proc/net/nf_conntrack` every second to track active directional IPv4 flows.
//! - Exports completed, active-timeout, and inactive-timeout flow records via UDP to all
//!   configured `/ip traffic-flow target` collectors (v1/v5, v9, or IPFIX v10).
//! - Publishes live `finished_flows`, `active_flows`, `unmanaged_packets`, and `unmanaged_bytes`
//!   counters to `/run/openros-traffic-flow.status` for WinBox 4 `Traffic Flow Settings -> Status`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const STATUS_FILE_PATH: &str = "/run/openros-traffic-flow.status";
const V9_TEMPLATE_ID: u16 = 256;
const MAX_FLOWS_PER_PACKET: usize = 28;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrafficFlowTarget {
    pub src_address: Option<IpAddr>,
    pub dst_address: IpAddr,
    pub port: u16,
    /// NetFlow version: 1, 5, 9, or 10 (IPFIX)
    pub version: u8,
    pub template_refresh: u32,
    pub template_timeout: u32,
    pub disabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrafficFlowConfig {
    pub enabled: bool,
    pub interfaces: Vec<String>,
    pub cache_entries: usize,
    pub active_timeout_secs: u64,
    pub inactive_timeout_secs: u64,
    pub targets: Vec<TrafficFlowTarget>,
    /// Subnet -> SNMP ifIndex mapping for populating INPUT_SNMP / OUTPUT_SNMP
    pub iface_subnets: Vec<(u32, u32, u16)>, // (net_u32, mask_u32, ifindex)
}

impl Default for TrafficFlowConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            interfaces: vec!["all".into()],
            cache_entries: 65536,
            active_timeout_secs: 1800,
            inactive_timeout_secs: 15,
            targets: Vec::new(),
            iface_subnets: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TrafficFlowStats {
    pub finished_flows: u64,
    pub active_flows: u64,
    pub unmanaged_packets: u64,
    pub unmanaged_bytes: u64,
}

impl TrafficFlowStats {
    pub fn write_status_file(&self) {
        let content = format!(
            "finished={}\nactive={}\nunmanaged_packets={}\nunmanaged_bytes={}\n",
            self.finished_flows, self.active_flows, self.unmanaged_packets, self.unmanaged_bytes
        );
        let tmp = format!("{STATUS_FILE_PATH}.tmp");
        if fs::write(&tmp, &content).is_ok() {
            let _ = fs::rename(&tmp, STATUS_FILE_PATH);
        }
    }

    pub fn read_status_file() -> Self {
        let mut s = Self::default();
        if let Ok(raw) = fs::read_to_string(STATUS_FILE_PATH) {
            for line in raw.lines() {
                if let Some((k, v)) = line.split_once('=')
                    && let Ok(n) = v.trim().parse::<u64>()
                {
                    match k.trim() {
                        "finished" => s.finished_flows = n,
                        "active" => s.active_flows = n,
                        "unmanaged_packets" => s.unmanaged_packets = n,
                        "unmanaged_bytes" => s.unmanaged_bytes = n,
                        _ => {}
                    }
                }
            }
        }
        s
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FlowKey {
    pub src_ip: Ipv4Addr,
    pub dst_ip: Ipv4Addr,
    pub src_port: u16,
    pub dst_port: u16,
    pub proto: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlowRecord {
    pub key: FlowKey,
    pub next_hop: Ipv4Addr,
    pub in_ifindex: u16,
    pub out_ifindex: u16,
    pub packets: u32,
    pub bytes: u32,
    pub first_uptime_ms: u32,
    pub last_uptime_ms: u32,
    pub tcp_flags: u8,
}

#[derive(Debug, Clone)]
struct TrackedFlow {
    first_seen_ms: u32,
    last_seen_ms: u32,
    last_change_at: Instant,
    first_exported_at: Instant,
    last_total_packets: u64,
    last_total_bytes: u64,
    cur_packets: u64,
    cur_bytes: u64,
    tcp_flags: u8,
}

/// Parse one `/proc/net/nf_conntrack` line into 1 or 2 directional IPv4 flow observations:
/// `(FlowKey, packets, bytes, tcp_flags)`.
pub fn parse_conntrack_line(line: &str) -> Vec<(FlowKey, u64, u64, u8)> {
    let toks: Vec<&str> = line.split_whitespace().collect();
    if toks.len() < 8 || toks[0] != "ipv4" {
        return Vec::new();
    }
    let proto: u8 = match toks.get(3).and_then(|s| s.parse::<u8>().ok()) {
        Some(p) => p,
        None => return Vec::new(),
    };

    let mut tcp_flags: u8 = 0;
    if proto == 6 {
        for &t in &toks[4..toks.len().min(8)] {
            match t {
                "SYN_SENT" => tcp_flags = 0x02,
                "SYN_RECV" => tcp_flags = 0x12,
                "ESTABLISHED" => tcp_flags = 0x18,
                "FIN_WAIT" | "CLOSE_WAIT" | "LAST_ACK" | "TIME_WAIT" => tcp_flags = 0x11,
                "CLOSE" => tcp_flags = 0x04,
                _ => {}
            }
        }
    }

    // Extract directional tuples: each tuple starts with `src=` and includes `dst=`, optional
    // `sport=`/`dport=`, and optional `packets=`/`bytes=`.
    let mut out = Vec::new();
    let mut i = 4usize;
    while i < toks.len() {
        if let Some(src_s) = toks[i].strip_prefix("src=") {
            let mut dst_s = "";
            let mut sport = 0u16;
            let mut dport = 0u16;
            let mut packets = 0u64;
            let mut bytes = 0u64;
            let mut saw_acct = false;
            i += 1;
            while i < toks.len() && !toks[i].starts_with("src=") {
                if let Some(v) = toks[i].strip_prefix("dst=") {
                    dst_s = v;
                } else if let Some(v) = toks[i].strip_prefix("sport=") {
                    sport = v.parse().unwrap_or(0);
                } else if let Some(v) = toks[i].strip_prefix("dport=") {
                    dport = v.parse().unwrap_or(0);
                } else if let Some(v) = toks[i].strip_prefix("packets=") {
                    packets = v.parse().unwrap_or(0);
                    saw_acct = true;
                } else if let Some(v) = toks[i].strip_prefix("bytes=") {
                    bytes = v.parse().unwrap_or(0);
                    saw_acct = true;
                }
                i += 1;
            }
            if let (Ok(src_ip), Ok(dst_ip)) = (src_s.parse::<Ipv4Addr>(), dst_s.parse::<Ipv4Addr>())
            {
                if !saw_acct {
                    packets = 1;
                    bytes = 64;
                }
                out.push((
                    FlowKey {
                        src_ip,
                        dst_ip,
                        src_port: sport,
                        dst_port: dport,
                        proto,
                    },
                    packets,
                    bytes,
                    tcp_flags,
                ));
            }
        } else {
            i += 1;
        }
    }
    out
}

fn lookup_ifindex(ip: Ipv4Addr, subnets: &[(u32, u32, u16)]) -> u16 {
    let ip_u = u32::from(ip);
    let mut best_mask = 0u32;
    let mut best_idx = 1u16;
    for &(net, mask, idx) in subnets {
        if (ip_u & mask) == (net & mask) && mask >= best_mask {
            best_mask = mask;
            best_idx = idx;
        }
    }
    best_idx
}

/// Encode a standard **NetFlow v5** UDP packet (24-byte header + N × 48-byte records).
pub fn encode_netflow_v5(
    flows: &[FlowRecord],
    sys_uptime_ms: u32,
    unix_secs: u32,
    unix_nsecs: u32,
    flow_seq: u32,
) -> Vec<u8> {
    let count = flows.len().min(30);
    let mut buf = Vec::with_capacity(24 + count * 48);
    buf.extend_from_slice(&5u16.to_be_bytes());
    buf.extend_from_slice(&(count as u16).to_be_bytes());
    buf.extend_from_slice(&sys_uptime_ms.to_be_bytes());
    buf.extend_from_slice(&unix_secs.to_be_bytes());
    buf.extend_from_slice(&unix_nsecs.to_be_bytes());
    buf.extend_from_slice(&flow_seq.to_be_bytes());
    buf.push(0); // engine_type
    buf.push(0); // engine_id
    buf.extend_from_slice(&0u16.to_be_bytes()); // sampling_interval

    for f in flows.iter().take(count) {
        buf.extend_from_slice(&f.key.src_ip.octets());
        buf.extend_from_slice(&f.key.dst_ip.octets());
        buf.extend_from_slice(&f.next_hop.octets());
        buf.extend_from_slice(&f.in_ifindex.to_be_bytes());
        buf.extend_from_slice(&f.out_ifindex.to_be_bytes());
        buf.extend_from_slice(&f.packets.to_be_bytes());
        buf.extend_from_slice(&f.bytes.to_be_bytes());
        buf.extend_from_slice(&f.first_uptime_ms.to_be_bytes());
        buf.extend_from_slice(&f.last_uptime_ms.to_be_bytes());
        buf.extend_from_slice(&f.key.src_port.to_be_bytes());
        buf.extend_from_slice(&f.key.dst_port.to_be_bytes());
        buf.push(0); // pad1
        buf.push(f.tcp_flags);
        buf.push(f.key.proto);
        buf.push(0); // tos
        buf.extend_from_slice(&0u16.to_be_bytes()); // src_as
        buf.extend_from_slice(&0u16.to_be_bytes()); // dst_as
        buf.push(0); // src_mask
        buf.push(0); // dst_mask
        buf.extend_from_slice(&0u16.to_be_bytes()); // pad2
    }
    buf
}

const TEMPLATE_FIELDS: [(u16, u16); 13] = [
    (8, 4),  // IPV4_SRC_ADDR
    (12, 4), // IPV4_DST_ADDR
    (15, 4), // IPV4_NEXT_HOP
    (10, 2), // INPUT_SNMP
    (14, 2), // OUTPUT_SNMP
    (2, 4),  // IN_PKTS
    (1, 4),  // IN_BYTES
    (22, 4), // FIRST_SWITCHED
    (21, 4), // LAST_SWITCHED
    (7, 2),  // L4_SRC_PORT
    (11, 2), // L4_DST_PORT
    (4, 1),  // PROTOCOL
    (6, 1),  // TCP_FLAGS
];

fn encode_v9_or_ipfix_record(buf: &mut Vec<u8>, f: &FlowRecord) {
    buf.extend_from_slice(&f.key.src_ip.octets());
    buf.extend_from_slice(&f.key.dst_ip.octets());
    buf.extend_from_slice(&f.next_hop.octets());
    buf.extend_from_slice(&f.in_ifindex.to_be_bytes());
    buf.extend_from_slice(&f.out_ifindex.to_be_bytes());
    buf.extend_from_slice(&f.packets.to_be_bytes());
    buf.extend_from_slice(&f.bytes.to_be_bytes());
    buf.extend_from_slice(&f.first_uptime_ms.to_be_bytes());
    buf.extend_from_slice(&f.last_uptime_ms.to_be_bytes());
    buf.extend_from_slice(&f.key.src_port.to_be_bytes());
    buf.extend_from_slice(&f.key.dst_port.to_be_bytes());
    buf.push(f.key.proto);
    buf.push(f.tcp_flags);
}

/// Encode a **NetFlow v9 (RFC 3954)** UDP packet (optional Template FlowSet + Data FlowSet).
pub fn encode_netflow_v9(
    flows: &[FlowRecord],
    include_template: bool,
    sys_uptime_ms: u32,
    unix_secs: u32,
    pkg_seq: u32,
    source_id: u32,
) -> Vec<u8> {
    let record_count = flows.len().min(MAX_FLOWS_PER_PACKET);
    // RFC 3954: header count = total FlowSet records (1 for template + record_count)
    let hdr_count = (if include_template { 1 } else { 0 }) + record_count;
    let mut buf = Vec::with_capacity(20 + 64 + record_count * 40);

    // 20-byte NetFlow v9 Header
    buf.extend_from_slice(&9u16.to_be_bytes());
    buf.extend_from_slice(&(hdr_count as u16).to_be_bytes());
    buf.extend_from_slice(&sys_uptime_ms.to_be_bytes());
    buf.extend_from_slice(&unix_secs.to_be_bytes());
    buf.extend_from_slice(&pkg_seq.to_be_bytes());
    buf.extend_from_slice(&source_id.to_be_bytes());

    if include_template {
        // Template FlowSet: ID=0, Length = 4 (hdr) + 4 (tpl hdr) + 13*4 = 60 bytes (already 4-byte aligned)
        let tpl_len: u16 = 4 + 4 + (TEMPLATE_FIELDS.len() as u16) * 4;
        buf.extend_from_slice(&0u16.to_be_bytes()); // FlowSet ID = 0 (Template)
        buf.extend_from_slice(&tpl_len.to_be_bytes());
        buf.extend_from_slice(&V9_TEMPLATE_ID.to_be_bytes());
        buf.extend_from_slice(&(TEMPLATE_FIELDS.len() as u16).to_be_bytes());
        for (ft, fl) in TEMPLATE_FIELDS {
            buf.extend_from_slice(&ft.to_be_bytes());
            buf.extend_from_slice(&fl.to_be_bytes());
        }
    }

    if record_count > 0 {
        let data_start = buf.len();
        buf.extend_from_slice(&V9_TEMPLATE_ID.to_be_bytes()); // FlowSet ID = 256
        buf.extend_from_slice(&0u16.to_be_bytes()); // placeholder length
        for f in flows.iter().take(record_count) {
            encode_v9_or_ipfix_record(&mut buf, f);
        }
        // Pad Data FlowSet to 4-byte boundary per RFC 3954
        while !(buf.len() - data_start).is_multiple_of(4) {
            buf.push(0);
        }
        let fs_len = (buf.len() - data_start) as u16;
        buf[data_start + 2..data_start + 4].copy_from_slice(&fs_len.to_be_bytes());
    }
    buf
}

/// Encode an **IPFIX v10 (RFC 7011)** UDP packet (optional Template Set + Data Set).
pub fn encode_ipfix_v10(
    flows: &[FlowRecord],
    include_template: bool,
    unix_secs: u32,
    flow_seq: u32,
    domain_id: u32,
) -> Vec<u8> {
    let record_count = flows.len().min(MAX_FLOWS_PER_PACKET);
    let mut buf = Vec::with_capacity(16 + 64 + record_count * 40);

    // 16-byte IPFIX Header
    buf.extend_from_slice(&10u16.to_be_bytes());
    buf.extend_from_slice(&0u16.to_be_bytes()); // placeholder total length
    buf.extend_from_slice(&unix_secs.to_be_bytes());
    buf.extend_from_slice(&flow_seq.to_be_bytes());
    buf.extend_from_slice(&domain_id.to_be_bytes());

    if include_template {
        let tpl_len: u16 = 4 + 4 + (TEMPLATE_FIELDS.len() as u16) * 4;
        buf.extend_from_slice(&2u16.to_be_bytes()); // Set ID = 2 (IPFIX Template Set)
        buf.extend_from_slice(&tpl_len.to_be_bytes());
        buf.extend_from_slice(&V9_TEMPLATE_ID.to_be_bytes());
        buf.extend_from_slice(&(TEMPLATE_FIELDS.len() as u16).to_be_bytes());
        for (ft, fl) in TEMPLATE_FIELDS {
            buf.extend_from_slice(&ft.to_be_bytes());
            buf.extend_from_slice(&fl.to_be_bytes());
        }
    }

    if record_count > 0 {
        let data_start = buf.len();
        buf.extend_from_slice(&V9_TEMPLATE_ID.to_be_bytes()); // Set ID = 256
        buf.extend_from_slice(&0u16.to_be_bytes()); // placeholder length
        for f in flows.iter().take(record_count) {
            encode_v9_or_ipfix_record(&mut buf, f);
        }
        while !(buf.len() - data_start).is_multiple_of(4) {
            buf.push(0);
        }
        let fs_len = (buf.len() - data_start) as u16;
        buf[data_start + 2..data_start + 4].copy_from_slice(&fs_len.to_be_bytes());
    }

    let total_len = buf.len() as u16;
    buf[2..4].copy_from_slice(&total_len.to_be_bytes());
    buf
}

#[derive(Default)]
struct TargetExporterState {
    seq: u32,
    pkts_since_template: u32,
    last_template_at: Option<Instant>,
}

fn read_uptime_ms() -> u32 {
    openros_sys::process_uptime_secs()
        .saturating_mul(1000)
        .min(u32::MAX as u64) as u32
}

fn send_flows_to_targets(
    flows: &[FlowRecord],
    targets: &[TrafficFlowTarget],
    target_state: &mut BTreeMap<String, TargetExporterState>,
) {
    if flows.is_empty() || targets.is_empty() {
        return;
    }
    let uptime_ms = read_uptime_ms();
    let now_dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let unix_secs = now_dur.as_secs().min(u32::MAX as u64) as u32;
    let unix_nsecs = now_dur.subsec_nanos();
    let now = Instant::now();

    for tgt in targets.iter().filter(|t| !t.disabled && t.port > 0) {
        let IpAddr::V4(dst_v4) = tgt.dst_address else {
            continue;
        };
        if dst_v4.is_unspecified() {
            continue;
        }
        let bind_addr = match tgt.src_address {
            Some(IpAddr::V4(src_v4)) if !src_v4.is_unspecified() => {
                SocketAddr::new(IpAddr::V4(src_v4), 0)
            }
            _ => SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0),
        };
        let Ok(sock) = UdpSocket::bind(bind_addr).or_else(|_| UdpSocket::bind("0.0.0.0:0")) else {
            continue;
        };
        let dest = SocketAddr::new(IpAddr::V4(dst_v4), tgt.port);
        let key = format!("{}:{}:v{}", dst_v4, tgt.port, tgt.version);
        let st = target_state.entry(key).or_default();

        for chunk in flows.chunks(MAX_FLOWS_PER_PACKET) {
            let need_tpl = st.last_template_at.is_none()
                || st.pkts_since_template >= tgt.template_refresh.clamp(1, 20)
                || st.last_template_at.is_some_and(|t| {
                    t.elapsed().as_secs() >= u64::from(tgt.template_timeout.clamp(5, 30))
                });

            let pkt = match tgt.version {
                1 | 5 => {
                    let p = encode_netflow_v5(chunk, uptime_ms, unix_secs, unix_nsecs, st.seq);
                    st.seq = st.seq.wrapping_add(chunk.len() as u32);
                    p
                }
                10 => {
                    let p = encode_ipfix_v10(chunk, need_tpl, unix_secs, st.seq, 1);
                    st.seq = st.seq.wrapping_add(chunk.len() as u32);
                    p
                }
                _ => {
                    // Default NetFlow v9 (RFC 3954)
                    st.seq = st.seq.wrapping_add(1);
                    encode_netflow_v9(chunk, need_tpl, uptime_ms, unix_secs, st.seq, 1)
                }
            };
            if sock.send_to(&pkt, dest).is_ok() {
                if need_tpl {
                    st.pkts_since_template = 0;
                    st.last_template_at = Some(now);
                } else {
                    st.pkts_since_template = st.pkts_since_template.saturating_add(1);
                }
            }
        }
    }
}

fn ensure_conntrack_hook(enable: bool) {
    let nft_bin = if std::path::Path::new("/sbin/nft").exists() {
        "/sbin/nft"
    } else if std::path::Path::new("/usr/sbin/nft").exists() {
        "/usr/sbin/nft"
    } else {
        "nft"
    };
    if enable {
        let _ = fs::write("/proc/sys/net/netfilter/nf_conntrack_acct", "1\n");
        // Ensure the kernel registers nf_conntrack hooks even on pure L3 routers with no firewall/NAT rules.
        let ruleset = "\
add table inet openros_tflow\n\
flush table inet openros_tflow\n\
add chain inet openros_tflow prerouting { type filter hook prerouting priority -150; policy accept; }\n\
add rule inet openros_tflow prerouting ct state new,established,related counter\n\
add chain inet openros_tflow output { type filter hook output priority -150; policy accept; }\n\
add rule inet openros_tflow output ct state new,established,related counter\n";
        use std::io::Write;
        use std::process::{Command, Stdio};
        if let Ok(mut child) = Command::new(nft_bin)
            .args(["-f", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(ruleset.as_bytes());
            }
            let _ = child.wait();
        }
    } else {
        let _ = std::process::Command::new(nft_bin)
            .args(["delete", "table", "inet", "openros_tflow"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}

fn is_collector_self_flow(key: &FlowKey, targets: &[TrafficFlowTarget]) -> bool {
    if key.proto != 17 {
        return false;
    }
    targets.iter().any(|t| {
        !t.disabled
            && t.port > 0
            && matches!(t.dst_address, IpAddr::V4(v4) if (key.dst_ip == v4 && key.dst_port == t.port) || (key.src_ip == v4 && key.src_port == t.port))
    })
}

/// Run the live Traffic Flow exporter background loop inside `openrosd`.
pub async fn run_traffic_flow_loop(config: Arc<Mutex<TrafficFlowConfig>>) {
    let mut table: HashMap<FlowKey, TrackedFlow> = HashMap::new();
    let mut target_state: BTreeMap<String, TargetExporterState> = BTreeMap::new();
    let mut stats = TrafficFlowStats::default();
    let mut hook_installed = false;
    let mut tick = tokio::time::interval(Duration::from_secs(1));

    loop {
        tick.tick().await;
        let cfg = config
            .lock()
            .expect("traffic_flow config mutex poisoned")
            .clone();
        if !cfg.enabled {
            if hook_installed {
                ensure_conntrack_hook(false);
                hook_installed = false;
            }
            if !table.is_empty() || stats.active_flows > 0 {
                table.clear();
                stats.active_flows = 0;
                stats.write_status_file();
            }
            continue;
        }

        if !hook_installed {
            ensure_conntrack_hook(true);
            hook_installed = true;
        }

        let Ok(raw) = fs::read_to_string("/proc/net/nf_conntrack") else {
            stats.active_flows = table.len() as u64;
            stats.write_status_file();
            continue;
        };

        let now = Instant::now();
        let uptime_ms = read_uptime_ms();
        let mut seen: HashSet<FlowKey> = HashSet::new();
        let mut export_batch: Vec<FlowRecord> = Vec::new();
        let cap = cfg.cache_entries.max(256);

        for line in raw.lines() {
            for (key, pkts, bytes, flags) in parse_conntrack_line(line) {
                if key.src_ip.is_loopback() && key.dst_ip.is_loopback() {
                    continue;
                }
                if is_collector_self_flow(&key, &cfg.targets) {
                    continue;
                }
                seen.insert(key);
                if let Some(entry) = table.get_mut(&key) {
                    if pkts != entry.cur_packets || bytes != entry.cur_bytes {
                        entry.last_change_at = now;
                        entry.last_seen_ms = uptime_ms;
                    }
                    // Handle conntrack counter reset if connection reused
                    if pkts < entry.last_total_packets || bytes < entry.last_total_bytes {
                        entry.last_total_packets = 0;
                        entry.last_total_bytes = 0;
                    }
                    entry.cur_packets = pkts;
                    entry.cur_bytes = bytes;
                    entry.tcp_flags |= flags;
                } else if table.len() < cap {
                    table.insert(
                        key,
                        TrackedFlow {
                            first_seen_ms: uptime_ms,
                            last_seen_ms: uptime_ms,
                            last_change_at: now,
                            first_exported_at: now,
                            last_total_packets: 0,
                            last_total_bytes: 0,
                            cur_packets: pkts,
                            cur_bytes: bytes,
                            tcp_flags: flags,
                        },
                    );
                } else {
                    stats.unmanaged_packets = stats.unmanaged_packets.saturating_add(pkts);
                    stats.unmanaged_bytes = stats.unmanaged_bytes.saturating_add(bytes);
                }
            }
        }

        // Export active flow deltas at least every 5s (real-time NDR/collector visibility)
        // without double counting (last_total_packets/bytes is updated on every export).
        let active_to = cfg.active_timeout_secs.clamp(1, 5);
        let inactive_to = cfg.inactive_timeout_secs.clamp(1, 10);

        // 1. Flush disappeared (finished) flows
        let finished_keys: Vec<FlowKey> = table
            .keys()
            .filter(|k| !seen.contains(k))
            .copied()
            .collect();
        for key in finished_keys {
            if let Some(entry) = table.remove(&key) {
                let d_pkts = entry.cur_packets.saturating_sub(entry.last_total_packets);
                let d_bytes = entry.cur_bytes.saturating_sub(entry.last_total_bytes);
                if d_pkts > 0 || d_bytes > 0 {
                    export_batch.push(FlowRecord {
                        key,
                        next_hop: Ipv4Addr::UNSPECIFIED,
                        in_ifindex: lookup_ifindex(key.src_ip, &cfg.iface_subnets),
                        out_ifindex: lookup_ifindex(key.dst_ip, &cfg.iface_subnets),
                        packets: d_pkts.min(u32::MAX as u64) as u32,
                        bytes: d_bytes.min(u32::MAX as u64) as u32,
                        first_uptime_ms: entry.first_seen_ms,
                        last_uptime_ms: entry.last_seen_ms,
                        tcp_flags: entry.tcp_flags,
                    });
                }
                stats.finished_flows = stats.finished_flows.saturating_add(1);
            }
        }

        // 2. Flush active-timeout or inactive-timeout deltas for still-present flows
        for (&key, entry) in &mut table {
            let d_pkts = entry.cur_packets.saturating_sub(entry.last_total_packets);
            let d_bytes = entry.cur_bytes.saturating_sub(entry.last_total_bytes);
            if d_pkts == 0 && d_bytes == 0 {
                continue;
            }
            let hit_active = entry.first_exported_at.elapsed().as_secs() >= active_to;
            let hit_inactive = entry.last_change_at.elapsed().as_secs() >= inactive_to;
            if hit_active || hit_inactive {
                export_batch.push(FlowRecord {
                    key,
                    next_hop: Ipv4Addr::UNSPECIFIED,
                    in_ifindex: lookup_ifindex(key.src_ip, &cfg.iface_subnets),
                    out_ifindex: lookup_ifindex(key.dst_ip, &cfg.iface_subnets),
                    packets: d_pkts.min(u32::MAX as u64) as u32,
                    bytes: d_bytes.min(u32::MAX as u64) as u32,
                    first_uptime_ms: entry.first_seen_ms,
                    last_uptime_ms: entry.last_seen_ms,
                    tcp_flags: entry.tcp_flags,
                });
                entry.last_total_packets = entry.cur_packets;
                entry.last_total_bytes = entry.cur_bytes;
                entry.first_seen_ms = uptime_ms;
                entry.first_exported_at = now;
                stats.finished_flows = stats.finished_flows.saturating_add(1);
            }
        }

        if !export_batch.is_empty() {
            send_flows_to_targets(&export_batch, &cfg.targets, &mut target_state);
        }

        stats.active_flows = table.len() as u64;
        stats.write_status_file();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_conntrack_and_encodes_v5_v9_and_ipfix() {
        let line = "ipv4     2 tcp      6 431999 ESTABLISHED src=192.168.200.10 dst=8.8.8.8 sport=54321 dport=443 packets=12 bytes=1840 src=8.8.8.8 dst=192.168.200.5 sport=443 dport=54321 packets=10 bytes=9420 [ASSURED] mark=0 use=2";
        let parsed = parse_conntrack_line(line);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].0.src_ip, Ipv4Addr::new(192, 168, 200, 10));
        assert_eq!(parsed[0].0.dst_ip, Ipv4Addr::new(8, 8, 8, 8));
        assert_eq!(parsed[0].0.src_port, 54321);
        assert_eq!(parsed[0].0.dst_port, 443);
        assert_eq!(parsed[0].0.proto, 6);
        assert_eq!(parsed[0].1, 12);
        assert_eq!(parsed[0].2, 1840);
        assert_eq!(parsed[1].1, 10);
        assert_eq!(parsed[1].2, 9420);

        let rec = FlowRecord {
            key: parsed[0].0,
            next_hop: Ipv4Addr::UNSPECIFIED,
            in_ifindex: 2,
            out_ifindex: 1,
            packets: 12,
            bytes: 1840,
            first_uptime_ms: 10_000,
            last_uptime_ms: 12_000,
            tcp_flags: 0x18,
        };

        let v5 = encode_netflow_v5(&[rec], 12_500, 1_735_000_000, 0, 1);
        assert_eq!(v5.len(), 24 + 48);
        assert_eq!(u16::from_be_bytes([v5[0], v5[1]]), 5);
        assert_eq!(u16::from_be_bytes([v5[2], v5[3]]), 1);

        let v9 = encode_netflow_v9(&[rec], true, 12_500, 1_735_000_000, 1, 1);
        assert_eq!(u16::from_be_bytes([v9[0], v9[1]]), 9);
        assert_eq!(u16::from_be_bytes([v9[2], v9[3]]), 2); // 1 template + 1 data record
        assert_eq!(v9.len() % 4, 0);

        let v10 = encode_ipfix_v10(&[rec], true, 1_735_000_000, 1, 1);
        assert_eq!(u16::from_be_bytes([v10[0], v10[1]]), 10);
        assert_eq!(u16::from_be_bytes([v10[2], v10[3]]) as usize, v10.len());
        assert_eq!(v10.len() % 4, 0);
    }
}
