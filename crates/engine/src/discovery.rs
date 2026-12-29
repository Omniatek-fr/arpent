//! Finds the SMB servers of the local network by asking once, to everybody: mDNS (Linux,
//! macOS, most NAS) and WS-Discovery (Windows, and NAS that show up in its file explorer).
//!
//! Whatever comes from the network is untrusted: sizes and counts are bounded, names are
//! cleaned, and only the machine that answered is contacted.
use crate::{Error, ErrorCode, Result, Task};
use quick_xml::{Reader, events::Event};
use socket2::{Domain, Protocol, SockAddr, Socket, Type};
use std::{
    collections::{HashMap, HashSet},
    io::{ErrorKind, Read, Write},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, TcpStream, UdpSocket},
    sync::{
        Mutex,
        mpsc::{Receiver, channel},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DiscoverySource {
    Mdns,
    WsDiscovery,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundServer {
    pub name: String,
    /// Never empty. Without IPv6 link-local addresses, unusable without their interface.
    pub addresses: Vec<IpAddr>,
    /// SMB port, when the server announces it.
    pub port: Option<u16>,
    pub source: DiscoverySource,
}

const MDNS_SERVICE: &str = "_smb._tcp.local.";
const WSD_GROUP: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 250), 3702);
/// How often cancellation is looked at.
const TICK: Duration = Duration::from_millis(100);
const HTTP_LIMIT: Duration = Duration::from_secs(2);
const MAX_BODY: usize = 64 * 1024;
const MAX_HEADERS: usize = 8 * 1024;
const MAX_NAME: usize = 63;
const MAX_ADDRESSES: usize = 16;
/// Per method: more than any local network, not enough to fill the memory.
const MAX_SERVERS: usize = 512;
/// One machine is one device, sometimes two (a printer server).
const MAX_DEVICES_PER_SENDER: usize = 4;
const METADATA_THREADS: usize = 8;

/// Listens for `duration` with both methods at the same time. `on_found` may be called from
/// several threads, and several times for the same server: see [`merge`]. An error only when
/// both methods fail, or on cancellation.
pub fn discover(duration: Duration, on_found: &(dyn Fn(FoundServer) + Sync), task: &Task) -> Result<()> {
    let deadline = Instant::now() + duration;
    let (mdns, wsd) = thread::scope(|scope| {
        let mdns = scope.spawn(|| browse_mdns(deadline, on_found, task));
        let wsd = probe_wsd(deadline, on_found, task);
        (mdns.join().unwrap_or_else(|_| Err(failed("mDNS", "stopped"))), wsd)
    });
    task.check()?;
    match (mdns, wsd) {
        (Err(mdns), Err(wsd)) => Err(Error::new(mdns.code, format!("{}; {}", mdns.detail, wsd.detail))),
        (mdns, wsd) => {
            for e in [mdns.err(), wsd.err()].into_iter().flatten() {
                log::warn!("discovery: {e}");
            }
            Ok(())
        }
    }
}

fn failed(method: &str, reason: impl std::fmt::Display) -> Error {
    Error::new(ErrorCode::Io, format!("{method}: {reason}"))
}

/// One entry per server: a common address, or the same name (ignoring case and `.local`),
/// means the same machine. The order of arrival is kept.
pub fn merge(found: Vec<FoundServer>) -> Vec<FoundServer> {
    let mut servers: Vec<FoundServer> = Vec::new();
    for new in found {
        let same = |known: &FoundServer| {
            name_key(&known.name) == name_key(&new.name) || known.addresses.iter().any(|a| new.addresses.contains(a))
        };
        // The new one may link servers that looked different so far.
        let (matching, others): (Vec<_>, Vec<_>) = servers.into_iter().enumerate().partition(|(_, s)| same(s));
        servers = others.into_iter().map(|(_, s)| s).collect();
        let position = matching.first().map_or(servers.len(), |(i, _)| *i);
        let merged = matching.into_iter().map(|(_, s)| s).chain([new]).reduce(|mut kept, other| {
            // A server without a readable name is named after its address.
            if kept.name.parse::<IpAddr>().is_ok() {
                kept.name = other.name;
            }
            kept.port = kept.port.or(other.port);
            kept.addresses.extend(other.addresses);
            kept
        });
        if let Some(mut server) = merged {
            server.addresses = tidy_addresses(server.addresses);
            servers.insert(position, server);
        }
    }
    servers
}

fn name_key(name: &str) -> String {
    let name = name.trim_end_matches('.').to_lowercase();
    name.strip_suffix(".local").map(String::from).unwrap_or(name)
}

/// Private IPv4 first, then other IPv4, then IPv6; no duplicate, nothing unusable.
fn tidy_addresses(addresses: impl IntoIterator<Item = IpAddr>) -> Vec<IpAddr> {
    let mut seen = HashSet::new();
    let mut addresses: Vec<IpAddr> = addresses
        .into_iter()
        .filter(|a| !a.is_unspecified() && !a.is_loopback() && !a.is_multicast() && *a != Ipv4Addr::BROADCAST)
        .filter(|a| !matches!(a, IpAddr::V6(v6) if v6.is_unicast_link_local()))
        .filter(|a| seen.insert(*a))
        .collect();
    addresses.sort_by_key(|a| match a {
        IpAddr::V4(v4) if v4.is_private() => 0,
        IpAddr::V4(_) => 1,
        IpAddr::V6(_) => 2,
    });
    addresses.truncate(MAX_ADDRESSES);
    addresses
}

/// `None` when nothing readable is left. Invisible formatting characters go too: they can
/// make a name look like another one.
fn clean_name(raw: &str) -> Option<String> {
    let invisible = |c: char| matches!(c, '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}' | '\u{FFFD}');
    let visible: String = raw.chars().filter(|c| !c.is_control() && !invisible(*c)).collect();
    let name: String = visible.trim().chars().take(MAX_NAME).collect();
    let name = name.trim_end();
    (!name.is_empty()).then(|| name.to_owned())
}

// ---------------------------------------------------------------------------- mDNS

fn browse_mdns(deadline: Instant, on_found: &(dyn Fn(FoundServer) + Sync), task: &Task) -> Result<()> {
    let daemon = mdns_sd::ServiceDaemon::new().map_err(|e| failed("mDNS", e))?;
    let events = daemon.browse(MDNS_SERVICE).map_err(|e| failed("mDNS", e));
    if let Ok(events) = &events {
        // A server is resolved again each time one more of its addresses is known.
        let mut reported: HashMap<String, FoundServer> = HashMap::new();
        while !task.is_cancelled() {
            let Some(left) = deadline.checked_duration_since(Instant::now()) else { break };
            let Ok(event) = events.recv_timeout(left.min(TICK)) else {
                if events.is_disconnected() {
                    break;
                }
                continue;
            };
            let mdns_sd::ServiceEvent::ServiceResolved(service) = event else { continue };
            let instance = service.fullname.strip_suffix(MDNS_SERVICE).unwrap_or(&service.fullname);
            let name = clean_name(&mdns_sd::instance_name_unescaped(&format!("{instance}{MDNS_SERVICE}")))
                .or_else(|| clean_name(&service.host));
            let addresses = tidy_addresses(service.addresses.iter().map(|a| a.to_ip_addr()));
            let Some(name) = name.filter(|_| !addresses.is_empty()) else { continue };
            let port = (service.port != 0).then_some(service.port);
            let server = FoundServer { name, addresses, port, source: DiscoverySource::Mdns };
            let known = reported.get(&service.fullname);
            if known != Some(&server) && (known.is_some() || reported.len() < MAX_SERVERS) {
                reported.insert(service.fullname.clone(), server.clone());
                on_found(server);
            }
        }
    }
    if let Ok(stopped) = daemon.shutdown() {
        let _ = stopped.recv_timeout(Duration::from_secs(1));
    }
    events.map(drop)
}

// -------------------------------------------------------------------- WS-Discovery

/// An answer to a Probe or to a Resolve.
#[derive(Debug, Default, PartialEq)]
struct Device {
    /// Its identity, `urn:uuid:…`.
    endpoint: String,
    types: Vec<String>,
    /// Where its description can be read. Often missing from the answer to a Probe: a Resolve
    /// asks for it.
    urls: Vec<String>,
}

impl Device {
    /// The prefix is free: only the local name tells.
    fn has_type(&self, name: &str) -> bool {
        self.types.iter().any(|t| t.rsplit(':').next() == Some(name))
    }
}

struct Link {
    socket: UdpSocket,
    address: if_addrs::Ifv4Addr,
}

impl Link {
    /// Multicast stays on the link; an answer that comes from elsewhere has no reason to be.
    fn is_neighbour(&self, sender: Ipv4Addr) -> bool {
        let mask = u32::from(self.address.netmask);
        sender.is_private() || (mask != 0 && u32::from(sender) & mask == u32::from(self.address.ip) & mask)
    }
}

fn open_links() -> Result<Vec<Link>> {
    let interfaces = if_addrs::get_if_addrs().map_err(|e| failed("WS-Discovery", e))?;
    let mut last_error = None;
    let mut links = Vec::new();
    for interface in interfaces {
        let if_addrs::IfAddr::V4(address) = interface.addr.clone() else { continue };
        // Virtual interfaces often report "unknown": only a clear "down" excludes.
        if address.ip.is_loopback() || interface.oper_status == if_addrs::IfOperStatus::Down {
            continue;
        }
        let open = || -> std::io::Result<UdpSocket> {
            let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
            socket.bind(&SockAddr::from(SocketAddrV4::new(address.ip, 0)))?;
            socket.set_multicast_if_v4(&address.ip)?;
            socket.set_multicast_ttl_v4(1)?;
            socket.set_nonblocking(true)?;
            Ok(socket.into())
        };
        match open() {
            Ok(socket) => links.push(Link { socket, address }),
            Err(e) => last_error = Some(failed("WS-Discovery", e)),
        }
    }
    match last_error {
        Some(e) if links.is_empty() => Err(e),
        _ => Ok(links),
    }
}

/// A device to describe: read its metadata, then report it.
struct Lead {
    device: Device,
    sender: Ipv4Addr,
}

fn probe_wsd(deadline: Instant, on_found: &(dyn Fn(FoundServer) + Sync), task: &Task) -> Result<()> {
    let links = open_links()?;
    let (leads, queue) = channel::<Lead>();
    let queue = Mutex::new(queue);
    thread::scope(|scope| {
        for _ in 0..METADATA_THREADS {
            scope.spawn(|| describe_devices(&queue, deadline, on_found, task));
        }
        // Dropped with the closure, which ends the threads above.
        let leads = leads;
        let probe_id = new_id();
        let probe = probe_message(&probe_id);
        // The same message again, as UDP may lose it. The identifier tells answers to our own
        // questions from anything else.
        let start = Instant::now();
        let mut sends = [0, 300, 1500].map(|ms| start + Duration::from_millis(ms)).into_iter().peekable();
        let mut questions: Vec<Question> = Vec::new();
        let mut devices: HashMap<Ipv4Addr, HashSet<String>> = HashMap::new();
        let mut buffer = vec![0; MAX_BODY];
        let mut send_error = None;
        let mut sent = false;
        while !task.is_cancelled() && Instant::now() < deadline {
            if sends.next_if(|at| *at <= Instant::now()).is_some() {
                for link in &links {
                    match link.socket.send_to(probe.as_bytes(), WSD_GROUP) {
                        Ok(_) => sent = true,
                        Err(e) => send_error = Some(failed("WS-Discovery", e)),
                    }
                }
            }
            for link in &links {
                // Bounded, so that a flood on one link neither blocks the others nor the end.
                for _ in 0..64 {
                    let (size, sender) = match link.socket.recv_from(&mut buffer) {
                        Ok((size, SocketAddr::V4(sender))) => (size, *sender.ip()),
                        Ok(_) => continue,
                        Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                        // Windows reports here an ICMP error caused by an earlier message.
                        Err(_) => continue,
                    };
                    if !link.is_neighbour(sender) {
                        continue;
                    }
                    let Some((relates_to, found)) = parse_matches(&buffer[..size]) else { continue };
                    let is_resolve = questions.iter().any(|q| q.id == relates_to && q.device.0 == sender);
                    if relates_to != probe_id && !is_resolve {
                        continue;
                    }
                    for device in found {
                        if !device.has_type("Computer") && !device.has_type("Device") {
                            continue;
                        }
                        if device.urls.is_empty() {
                            let reported = devices.get(&sender).is_some_and(|known| known.contains(&device.endpoint));
                            if !is_resolve && !reported {
                                ask_address(&mut questions, link, (sender, device.endpoint));
                            }
                            continue;
                        }
                        if devices.len() >= MAX_SERVERS && !devices.contains_key(&sender) {
                            continue;
                        }
                        let known = devices.entry(sender).or_default();
                        if known.len() < MAX_DEVICES_PER_SENDER && known.insert(device.endpoint.clone()) {
                            let _ = leads.send(Lead { device, sender });
                        }
                    }
                }
            }
            thread::sleep(Duration::from_millis(25));
        }
        match send_error {
            Some(e) if !sent => Err(e),
            _ => Ok(()),
        }
    })
}

/// A Resolve that was sent.
struct Question {
    id: String,
    device: (Ipv4Addr, String),
    sent: usize,
}

/// Asked again when the device answers the repeated Probe: UDP may have lost the first one.
fn ask_address(questions: &mut Vec<Question>, link: &Link, device: (Ipv4Addr, String)) {
    let index = match questions.iter().position(|q| q.device == device) {
        Some(index) => index,
        None => {
            let from_sender = questions.iter().filter(|q| q.device.0 == device.0).count();
            if questions.len() >= MAX_SERVERS || from_sender >= MAX_DEVICES_PER_SENDER {
                return;
            }
            questions.push(Question { id: new_id(), device, sent: 0 });
            questions.len() - 1
        }
    };
    let question = &mut questions[index];
    if question.sent < 3 {
        question.sent += 1;
        let message = resolve_message(&question.id, &question.device.1);
        let _ = link.socket.send_to(message.as_bytes(), WSD_GROUP);
    }
}

fn describe_devices(
    queue: &Mutex<Receiver<Lead>>,
    deadline: Instant,
    on_found: &(dyn Fn(FoundServer) + Sync),
    task: &Task,
) {
    loop {
        let lead = queue.lock().unwrap_or_else(|e| e.into_inner()).recv();
        let Ok(Lead { device, sender }) = lead else { return };
        if task.is_cancelled() || Instant::now() >= deadline {
            continue;
        }
        let name = fetch_metadata(&device, sender).and_then(|body| computer_name(&body));
        // Printers and cameras answer too. Without a name, only an explicit "Computer" counts.
        let name = name.or_else(|| device.has_type("Computer").then(|| sender.to_string()));
        if let Some(name) = name {
            let addresses = tidy_addresses([IpAddr::V4(sender)]);
            if !addresses.is_empty() && !task.is_cancelled() {
                on_found(FoundServer { name, addresses, port: None, source: DiscoverySource::WsDiscovery });
            }
        }
    }
}

fn new_id() -> String {
    uuid::Uuid::new_v4().urn().to_string()
}

const ACTION: &str = "http://schemas.xmlsoap.org/ws/2005/04/discovery";

/// Some devices compare text instead of reading XML: the prefixes are those Windows uses.
fn envelope(to: &str, action: &str, id: &str, extra_header: &str, body: &str) -> String {
    format!(
        concat!(
            r#"<?xml version="1.0" encoding="utf-8"?>"#,
            r#"<soap:Envelope xmlns:soap="http://www.w3.org/2003/05/soap-envelope""#,
            r#" xmlns:wsa="http://schemas.xmlsoap.org/ws/2004/08/addressing""#,
            r#" xmlns:wsd="http://schemas.xmlsoap.org/ws/2005/04/discovery""#,
            r#" xmlns:wsdp="http://schemas.xmlsoap.org/ws/2006/02/devprof">"#,
            "<soap:Header><wsa:To>{}</wsa:To><wsa:Action>{}</wsa:Action><wsa:MessageID>{}</wsa:MessageID>{}",
            "</soap:Header><soap:Body>{}</soap:Body></soap:Envelope>"
        ),
        quick_xml::escape::escape(to),
        action,
        id,
        extra_header,
        body
    )
}

fn probe_message(id: &str) -> String {
    let body = "<wsd:Probe><wsd:Types>wsdp:Device</wsd:Types></wsd:Probe>";
    envelope("urn:schemas-xmlsoap-org:ws:2005:04:discovery", &format!("{ACTION}/Probe"), id, "", body)
}

fn resolve_message(id: &str, endpoint: &str) -> String {
    let body = format!(
        "<wsd:Resolve><wsa:EndpointReference><wsa:Address>{}</wsa:Address></wsa:EndpointReference></wsd:Resolve>",
        quick_xml::escape::escape(endpoint)
    );
    envelope("urn:schemas-xmlsoap-org:ws:2005:04:discovery", &format!("{ACTION}/Resolve"), id, "", &body)
}

/// Calls `visit` with the local name and the text of each element, when it closes. Stops at
/// the first error: what was complete before it has been seen.
fn read_elements(xml: &[u8], mut visit: impl FnMut(&str, &str)) {
    let xml = String::from_utf8_lossy(xml);
    let mut reader = Reader::from_str(&xml);
    let mut open: Vec<String> = Vec::new();
    // Text of the innermost element only: the elements of interest have no child.
    let mut text = String::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(tag)) => {
                if open.len() == 32 {
                    return;
                }
                open.push(tag.local_name().as_ref().to_owned());
                text.clear();
            }
            Ok(Event::Empty(tag)) => visit(tag.local_name().as_ref(), ""),
            Ok(Event::End(_)) => {
                let Some(name) = open.pop() else { return };
                visit(&name, text.trim());
                text.clear();
            }
            Ok(Event::Text(part)) => text.push_str(&part),
            Ok(Event::CData(part)) => text.push_str(&part),
            Ok(Event::GeneralRef(entity)) => match entity.resolve_char_ref() {
                Ok(Some(c)) => text.push(c),
                _ => text.push_str(quick_xml::escape::resolve_predefined_entity(&entity).unwrap_or_default()),
            },
            Ok(Event::Eof) | Err(_) => return,
            Ok(_) => {}
        }
    }
}

/// Reads ProbeMatches and ResolveMatches: the question answered, and the devices.
fn parse_matches(xml: &[u8]) -> Option<(String, Vec<Device>)> {
    let words = |text: &str| text.split_whitespace().take(16).map(String::from).collect::<Vec<_>>();
    let mut relates_to = None;
    let mut devices = Vec::new();
    let mut device = Device::default();
    read_elements(xml, |name, text| match name {
        "RelatesTo" => relates_to = Some(text.to_owned()),
        "Address" => device.endpoint = text.to_owned(),
        "Types" => device.types = words(text),
        "XAddrs" => device.urls = words(text),
        "ProbeMatch" | "ResolveMatch" => {
            let device = std::mem::take(&mut device);
            let plausible = (1..=256).contains(&device.endpoint.len());
            if plausible && devices.len() < MAX_DEVICES_PER_SENDER {
                devices.push(device);
            }
        }
        // `Address` also exists in the header (ReplyTo).
        "Header" => device = Device::default(),
        _ => {}
    });
    Some((relates_to?, devices))
}

/// `NAME/Workgroup:GROUP`, `NAME/Domain:DOMAIN` or `NAME/NotJoined`; some write `\`.
fn computer_name(metadata: &[u8]) -> Option<String> {
    let mut found = None;
    read_elements(metadata, |name, text| {
        if name == "Computer" && found.is_none() {
            found = text.split(['/', '\\']).next().and_then(clean_name);
        }
    });
    found
}

/// Socket address and path, only for plain HTTP on the very machine that answered.
fn metadata_target(url: &str, sender: Ipv4Addr) -> Option<(SocketAddr, &str)> {
    let rest =
        url.strip_prefix("http://").filter(|_| url.len() <= 1024 && url.bytes().all(|b| b.is_ascii_graphic()))?;
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (authority, 80),
    };
    // No other service of the machine may be reached by naming its port here.
    let allowed = host.parse::<Ipv4Addr>().ok()? == sender && (port == 80 || port >= 1024);
    allowed.then_some((SocketAddr::from((sender, port)), if path.is_empty() { "/" } else { path }))
}

/// WS-Transfer Get, on the first usable address of the device.
fn fetch_metadata(device: &Device, sender: Ipv4Addr) -> Option<Vec<u8>> {
    let (address, path) = device.urls.iter().find_map(|url| metadata_target(url, sender))?;
    let reply_to = concat!(
        "<wsa:ReplyTo><wsa:Address>http://schemas.xmlsoap.org/ws/2004/08/addressing/role/anonymous",
        "</wsa:Address></wsa:ReplyTo>"
    );
    let action = "http://schemas.xmlsoap.org/ws/2004/09/transfer/Get";
    let body = envelope(&device.endpoint, action, &new_id(), reply_to, "");
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/soap+xml\r\n\
         User-Agent: WSDAPI\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    match http_exchange(address, request.as_bytes()) {
        Ok(response) => http_body(&response),
        Err(e) => {
            log::debug!("discovery: metadata of {address}: {e}");
            None
        }
    }
}

/// Everything within [`HTTP_LIMIT`]. A time-out or an excess gives what was received so far.
fn http_exchange(address: SocketAddr, request: &[u8]) -> std::io::Result<Vec<u8>> {
    let deadline = Instant::now() + HTTP_LIMIT;
    let left = || deadline.checked_duration_since(Instant::now()).filter(|d| !d.is_zero());
    let mut stream = TcpStream::connect_timeout(&address, HTTP_LIMIT)?;
    stream.set_write_timeout(Some(left().ok_or(ErrorKind::TimedOut)?))?;
    stream.write_all(request)?;
    let mut response = Vec::new();
    let mut block = [0; 4096];
    while let Some(left) = left().filter(|_| response.len() < MAX_HEADERS + MAX_BODY && !is_complete(&response)) {
        stream.set_read_timeout(Some(left))?;
        match stream.read(&mut block) {
            Ok(0) => break,
            Ok(n) => response.extend_from_slice(&block[..n]),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    Ok(response)
}

fn split_headers(response: &[u8]) -> Option<(&str, &[u8])> {
    let end = response.windows(4).take(MAX_HEADERS).position(|w| w == b"\r\n\r\n")?;
    Some((std::str::from_utf8(&response[..end]).ok()?, &response[end + 4..]))
}

fn header<'a>(headers: &'a str, name: &str) -> Option<&'a str> {
    let mut lines = headers.split("\r\n").filter_map(|line| line.split_once(':'));
    lines.find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.trim())
}

fn is_complete(response: &[u8]) -> bool {
    let Some((headers, body)) = split_headers(response) else { return false };
    match header(headers, "Content-Length").and_then(|v| v.parse::<usize>().ok()) {
        Some(length) => body.len() >= length,
        None => header(headers, "Transfer-Encoding").is_some() && body.ends_with(b"0\r\n\r\n"),
    }
}

fn http_body(response: &[u8]) -> Option<Vec<u8>> {
    let (headers, mut body) = split_headers(response)?;
    if headers.split(' ').nth(1) != Some("200") {
        return None;
    }
    if !header(headers, "Transfer-Encoding").is_some_and(|v| v.eq_ignore_ascii_case("chunked")) {
        return Some(body[..body.len().min(MAX_BODY)].to_vec());
    }
    let mut whole = Vec::new();
    while let Some(end) = body.windows(2).position(|w| w == b"\r\n") {
        let size = std::str::from_utf8(&body[..end]).ok()?.split(';').next()?.trim();
        let size = usize::from_str_radix(size, 16).ok()?;
        body = &body[end + 2..];
        let taken = size.min(body.len()).min(MAX_BODY - whole.len());
        whole.extend_from_slice(&body[..taken]);
        // The last chunk, or a truncated one.
        if size == 0 || taken < size {
            break;
        }
        body = body.get(size + 2..).unwrap_or_default();
    }
    Some(whole)
}

// ------------------------------------------------------------------ typed addresses

/// Reads an address as people write it: `nas`, `10.0.0.5:4445`, `\\nas\share`,
/// `smb://nas/share`, `[fe80::1]:445`. Gives the host, without brackets, and the port.
pub fn parse_address(text: &str) -> Result<(String, Option<u16>)> {
    // The text is never repeated in the message: it may contain a password.
    let invalid = |detail: &str| Error::new(ErrorCode::InvalidName, detail);
    let text = text.trim();
    let rest = match text.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("smb") => rest,
        Some(_) => return Err(invalid("only smb:// addresses are accepted")),
        None => text.strip_prefix(r"\\").or_else(|| text.strip_prefix("//")).unwrap_or(text),
    };
    let authority = rest.split(['/', '\\']).next().unwrap_or_default();
    // Before the first `/`, or after it when the password contains one.
    if authority.contains('@') || (authority.contains(':') && rest.contains('@')) {
        return Err(invalid("type the user name and the password in the sign-in dialog, not in the address"));
    }
    let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
        let (host, after) = bracketed.split_once(']').ok_or_else(|| invalid("missing ] in the address"))?;
        if !is_ipv6(host) {
            return Err(invalid("not an IPv6 address between brackets"));
        }
        match after.strip_prefix(':') {
            Some(port) => (host, Some(port)),
            None if after.is_empty() => (host, None),
            None => return Err(invalid("unexpected text after ]")),
        }
    } else if is_ipv6(authority) {
        (authority, None)
    } else {
        match authority.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        }
    };
    let port = match port {
        // `parse` alone would accept a sign.
        Some(port) if port.bytes().all(|b| b.is_ascii_digit()) => {
            Some(port.parse().ok().filter(|p| *p != 0).ok_or_else(|| invalid("invalid port number"))?)
        }
        Some(_) => return Err(invalid("invalid port number")),
        None => None,
    };
    let is_name = (1..=253).contains(&host.len())
        && host.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && host.starts_with(|c: char| c.is_alphanumeric() || c == '_')
        && !host.contains("..");
    if !is_name && !is_ipv6(host) {
        return Err(invalid("not a server name or address"));
    }
    Ok((host.to_owned(), port))
}

/// With or without an interface (`fe80::1%eth0`).
fn is_ipv6(text: &str) -> bool {
    let (address, zone) = text.split_once('%').unwrap_or((text, "0"));
    let zone_is_valid = (1..=32).contains(&zone.len())
        && zone.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    address.parse::<Ipv6Addr>().is_ok() && zone_is_valid
}

#[cfg(test)]
mod tests {
    use super::*;

    const MATCHES: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<soap:Envelope xmlns:soap="http://www.w3.org/2003/05/soap-envelope" xmlns:wsa="a" xmlns:wsd="b" xmlns:wsdp="c" xmlns:pub="d">
<soap:Header><wsa:ReplyTo><wsa:Address>urn:header</wsa:Address></wsa:ReplyTo>
<wsa:RelatesTo>urn:uuid:42</wsa:RelatesTo></soap:Header>
<soap:Body><wsd:ProbeMatches><wsd:ProbeMatch>
<wsa:EndpointReference><wsa:Address>urn:uuid:dev&#45;1</wsa:Address></wsa:EndpointReference>
<wsd:Types>wsdp:Device pub:Computer</wsd:Types>
<wsd:XAddrs>http://[fe80::1]:5357/x http://192.168.1.9:5357/abc/</wsd:XAddrs>
</wsd:ProbeMatch></wsd:ProbeMatches></soap:Body></soap:Envelope>"#;

    #[test]
    fn matches_from_the_network() {
        let (relates_to, devices) = parse_matches(MATCHES.as_bytes()).unwrap();
        assert_eq!(relates_to, "urn:uuid:42");
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].endpoint, "urn:uuid:dev-1");
        assert!(devices[0].has_type("Computer") && devices[0].has_type("Device") && !devices[0].has_type("Print"));

        let sender = Ipv4Addr::new(192, 168, 1, 9);
        let target = |from| devices[0].urls.iter().find_map(|u| metadata_target(u, from));
        assert_eq!(target(sender), Some((SocketAddr::from((sender, 5357)), "/abc/")));
        assert_eq!(target(Ipv4Addr::new(192, 168, 1, 8)), None, "only the sender is contacted");
        for hostile in ["http://192.168.1.9:22/", "http://192.168.1.9@evil/", "https://192.168.1.9/", "http://evil/"] {
            assert_eq!(metadata_target(hostile, sender), None, "{hostile}");
        }

        // Cut anywhere, or with any byte replaced: no panic, and never an incomplete device.
        for end in 0..MATCHES.len() {
            for device in parse_matches(&MATCHES.as_bytes()[..end]).map(|m| m.1).unwrap_or_default() {
                assert_eq!(device, devices[0]);
            }
            for byte in [0, b'<', b'&', 0xFF] {
                let mut damaged = MATCHES.as_bytes().to_vec();
                damaged[end] = byte;
                let _ = parse_matches(&damaged);
            }
        }
        let flood =
            MATCHES.replace("</wsd:ProbeMatches>", &MATCHES[MATCHES.find("<wsd:ProbeMatch>").unwrap()..].repeat(99));
        assert!(parse_matches(flood.as_bytes()).is_none_or(|m| m.1.len() <= MAX_DEVICES_PER_SENDER));
        read_elements("<a>".repeat(100_000).as_bytes(), |_, _| {});
    }

    #[test]
    fn computer_names() {
        let name = |text: &str| computer_name(format!("<m><p:Computer>{text}</p:Computer></m>").as_bytes());
        assert_eq!(name("NAS/Workgroup:WORKGROUP").as_deref(), Some("NAS"));
        assert_eq!(name("PC-1\\Domain:CORP").as_deref(), Some("PC-1"));
        assert_eq!(name(" R&amp;D&#7;&#x202E;\u{0}x\n/NotJoined").as_deref(), Some("R&Dx"));
        assert_eq!(name(&"é".repeat(5000)).unwrap().chars().count(), MAX_NAME);
        assert_eq!(name("/Workgroup:X"), None);
        assert_eq!(computer_name(b"<m><p:Computer>NAS"), None);
    }

    #[test]
    fn http_answers() {
        let body = |response: &str| http_body(response.as_bytes()).map(|b| String::from_utf8(b).unwrap());
        assert_eq!(body("HTTP/1.0 200 OK\r\nServer: x\r\n\r\n<a/>").as_deref(), Some("<a/>"));
        let chunked = "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n3\r\n<a>\r\n4;x=y\r\n</a>\r\n0\r\n\r\n";
        assert_eq!(body(chunked).as_deref(), Some("<a></a>"));
        assert!(is_complete(chunked.as_bytes()) && !is_complete(&chunked.as_bytes()[..60]));
        let lying = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffffff\r\n<a>";
        assert_eq!(body(lying).as_deref(), Some("<a>"));
        assert_eq!(body("HTTP/1.1 404 Not Found\r\n\r\nx"), None);
        assert_eq!(body(&format!("HTTP/1.1 200 OK\r\n\r\n{}", "x".repeat(MAX_BODY * 2))).unwrap().len(), MAX_BODY);
    }

    #[test]
    fn merge_same_server() {
        let server = |name: &str, addresses: &[&str], port| FoundServer {
            name: name.into(),
            addresses: addresses.iter().map(|a| a.parse().unwrap()).collect(),
            port,
            source: DiscoverySource::Mdns,
        };
        let merged = merge(vec![
            server("192.168.1.9", &["192.168.1.9"], None),
            server("other", &["192.168.1.20"], None),
            server("nas.local.", &["2001:db8::1", "8.8.8.8"], Some(445)),
            // Links the first and the third.
            server("NAS", &["192.168.1.9"], None),
        ]);
        assert_eq!(
            merged,
            [
                server("nas.local.", &["192.168.1.9", "8.8.8.8", "2001:db8::1"], Some(445)),
                server("other", &["192.168.1.20"], None),
            ]
        );
    }

    #[test]
    fn typed_addresses() {
        for (text, host, port) in [
            (" nas ", "nas", None),
            ("10.0.0.5", "10.0.0.5", None),
            (r"\\nas\share\dir", "nas", None),
            ("//nas/share", "nas", None),
            ("SMB://nas.local:4445/share", "nas.local", Some(4445)),
            ("[fe80::1]:445", "fe80::1", Some(445)),
            ("fe80::1%eth0", "fe80::1%eth0", None),
            (r"\\nas\share@home", "nas", None),
        ] {
            assert_eq!(parse_address(text).unwrap(), (host.to_owned(), port), "{text}");
        }
        for text in ["", "smb://", "http://nas", "nas:0", "nas:+5", "nas:70000", "a b", "[nas]:1", "[::1", "-x", "a..b"]
        {
            assert_eq!(parse_address(text).unwrap_err().code, ErrorCode::InvalidName, "{text}");
        }
        for text in ["smb://bob:hunter2@nas/x", "bob@nas", "bob:hun/ter2@nas"] {
            let error = parse_address(text).unwrap_err();
            assert!(error.detail.contains("dialog") && !error.to_string().contains("hun"), "{error}");
        }
    }

    /// Prints what the network answers. Only in a network made for it:
    /// `ARPENT_TEST_DISCOVERY=<server name> cargo test real_discovery -- --nocapture`.
    #[test]
    fn real_discovery() {
        let Ok(expected) = std::env::var("ARPENT_TEST_DISCOVERY") else { return };
        let found = Mutex::new(Vec::new());
        discover(Duration::from_secs(4), &|server| found.lock().unwrap().push(server), &Task::new()).unwrap();
        let found = found.into_inner().unwrap();
        println!("{found:#?}");
        for source in [DiscoverySource::Mdns, DiscoverySource::WsDiscovery] {
            assert!(found.iter().any(|s| s.source == source && s.name.eq_ignore_ascii_case(&expected)), "{source:?}");
        }
        assert_eq!(merge(found).len(), 1);
    }
}
