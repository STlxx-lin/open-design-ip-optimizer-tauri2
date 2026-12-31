//! 真实 Cloudflare 优选扫描：移植自上游 cf_pin.py。
//!
//! 流程：
//! 1. 候选池：默认 162.159.0.0/16 与 104.26.0.0/16 隔 2 个 /24 取 .1（256 个）；full 模式补官方其余段。
//! 2. 粗筛：TCP 443 连接（2 次尝试、1.0s 超时、并发 96），任一成功即入围，按最快 rtt 排序。
//! 3. trace：对前 top 个取 `/cdn-cgi/trace` 识别真实落地机房，近端机房（NEAR_COLOS）优先。
//! 4. 域名实测轮：对入围候选逐个 IP × 5 个默认域名，用真实 SNI/Host 做完整 TLS + HTTP 请求首字节计时。
//!    - 窗口 FINAL_WINDOW_S（默认 20s），间隔 FINAL_INTERVAL_S（50ms），单次超时 DOMAIN_TIMEOUT（1.5s）。
//!    - 超时/连接失败按 999ms 惩罚值计入样本；HTTP >= 400 或 CF `error code:` 直接判 blocked 并停止该域名采样。
//!    - 同一 IP 的多个域名并发测（最多 8 个），不同 IP 之间并发 DOMAIN_WORKERS（12）。
//! 5. 淘汰与排序：blocked 不进入结果；最差域名 p95 >= 999 淘汰；合格项按各域名 p50 平均值升序。
//! 6. 写前闸门（cert_ok + http_probe）：真实证书链 + 主机名校验通过，且确认 IP 为该 zone 服务（无 4xx/1034）。

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, Semaphore};
use tokio_rustls::{client::TlsStream, TlsConnector};
use tokio_util::sync::CancellationToken;

pub const FINAL_TIMEOUT_MS: f64 = 999.0;
pub const P95_REJECT_MS: f64 = 999.0;
pub const HTTP_BAD_STATUS: u16 = 400;

pub const NEAR_COLOS: [&str; 9] = ["HKG", "NRT", "KIX", "ICN", "SIN", "TPE", "BKK", "MNL", "SGN"];

pub const CF_RANGES_V4: [&str; 15] = [
    "173.245.48.0/20",
    "103.21.244.0/22",
    "103.22.200.0/22",
    "103.31.4.0/22",
    "141.101.64.0/18",
    "108.162.192.0/18",
    "190.93.240.0/20",
    "188.114.96.0/20",
    "197.234.240.0/22",
    "198.41.128.0/17",
    "162.159.0.0/16",
    "104.16.0.0/13",
    "104.24.0.0/14",
    "172.64.0.0/13",
    "131.0.72.0/22",
];

pub const PRIORITY_RANGES: [(&str, u32); 2] = [("162.159.0.0/16", 2), ("104.26.0.0/16", 2)];

#[derive(Debug, Clone)]
pub struct ScanParams {
    pub full: bool,
    pub window: Duration,
    pub interval: Duration,
    pub domain_timeout: Duration,
    pub domain_workers: usize,
    pub top: usize,
    pub n_final: usize,
}

impl Default for ScanParams {
    fn default() -> Self {
        Self {
            full: false,
            window: Duration::from_secs(20),
            interval: Duration::from_millis(50),
            domain_timeout: Duration::from_millis(1500),
            domain_workers: 16,
            top: 16,
            n_final: 16,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DomainStat {
    pub p50: f64,
    pub p95: f64,
    pub blocked: u16,
}

#[derive(Debug, Clone)]
pub struct IpResult {
    pub ip: Ipv4Addr,
    pub colo: String,
    pub p50: f64,
    pub p95: f64,
    pub blocked: u16,
    pub reject: bool,
}

#[derive(Debug, Clone)]
pub struct ScanEvent {
    pub total_ips: usize,
    pub tested_ips: usize,
    /// 本轮新通过的可用候选（已按 p50 升序）。
    pub accepted: Vec<IpResult>,
}

fn parse_cidr_range(cidr: &str) -> (u32, u32) {
    let (ip_str, prefix_str) = cidr.split_once('/').expect("cidr");
    let ip: Ipv4Addr = ip_str.parse().expect("ipv4");
    let prefix: u32 = prefix_str.parse().expect("prefix");
    let addr = u32::from_be_bytes(ip.octets());
    let mask = if prefix == 0 { 0 } else { u32::MAX << (32 - prefix) };
    let net = addr & mask;
    let broadcast = net | !mask;
    (net, broadcast)
}

fn subnets_24(cidr: &str) -> Vec<u32> {
    let (net, broadcast) = parse_cidr_range(cidr);
    let last_net = broadcast & !255;
    let mut out = Vec::new();
    let mut cur = net;
    while cur <= last_net {
        out.push(cur);
        cur += 256;
    }
    out
}

fn network_address(cidr: &str) -> u32 {
    let (net, _) = parse_cidr_range(cidr);
    net
}

fn overlaps_priority(cidr: &str) -> bool {
    let a_net = network_address(cidr);
    let (net, bc) = parse_cidr_range(cidr);
    for (p, _) in PRIORITY_RANGES {
        let p_net = network_address(p);
        let p_last = p_net + 65535;
        if (net <= p_last && bc >= p_net) || (a_net >= p_net && a_net <= p_last) {
            return true;
        }
    }
    false
}

/// 与上游 build_candidates(quick) 完全一致的候选 IP 列表（按数值升序、去重）。
pub fn build_candidates(quick: bool) -> Vec<Ipv4Addr> {
    let mut out: Vec<u32> = Vec::new();
    for (cidr, every) in PRIORITY_RANGES {
        let subs = subnets_24(cidr);
        for s in subs.iter().step_by(every as usize) {
            out.push(s + 1);
        }
    }
    if !quick {
        for cidr in CF_RANGES_V4 {
            if overlaps_priority(cidr) {
                continue;
            }
            let subs = subnets_24(cidr);
            let step = std::cmp::max(1, subs.len() / 20);
            for s in subs.iter().step_by(step).take(20) {
                out.push(s + 1);
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out.into_iter().map(Ipv4Addr::from).collect()
}

fn percentile(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return FINAL_TIMEOUT_MS;
    }
    if sorted.len() == 1 {
        return sorted[0];
    }
    let pos = (sorted.len() - 1) as f64 * q;
    let lo = pos as usize;
    let hi = (lo + 1).min(sorted.len() - 1);
    sorted[lo] + (sorted[hi] - sorted[lo]) * (pos - lo as f64)
}

async fn tcp_connect_timeout(ip: Ipv4Addr, timeout: Duration) -> io::Result<TcpStream> {
    let addr = SocketAddr::new(IpAddr::V4(ip), 443);
    match tokio::time::timeout(timeout, TcpStream::connect(addr)).await {
        Ok(Ok(s)) => {
            let _ = s.set_nodelay(true);
            Ok(s)
        }
        Ok(Err(e)) => Err(e),
        Err(_) => Err(io::Error::new(io::ErrorKind::TimedOut, "tcp connect timeout")),
    }
}

async fn tcp_rtt(ip: Ipv4Addr) -> Option<f64> {
    let mut best: Option<f64> = None;
    for _ in 0..2 {
        let t0 = Instant::now();
        if let Ok(stream) = tcp_connect_timeout(ip, Duration::from_millis(1000)).await {
            drop(stream);
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            if best.map(|b| ms < b).unwrap_or(true) {
                best = Some(ms);
            }
        }
    }
    best
}

/// 测速阶段使用：不校验证书（与上游 ssl.CERT_NONE 一致，仅为测延迟）。
#[derive(Debug)]
struct NoVerify;

impl ServerCertVerifier for NoVerify {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![
            SignatureScheme::RSA_PKCS1_SHA256,
            SignatureScheme::RSA_PKCS1_SHA384,
            SignatureScheme::RSA_PKCS1_SHA512,
            SignatureScheme::ECDSA_NISTP256_SHA256,
            SignatureScheme::ECDSA_NISTP384_SHA384,
            SignatureScheme::ED25519,
            SignatureScheme::RSA_PSS_SHA256,
            SignatureScheme::RSA_PSS_SHA384,
            SignatureScheme::RSA_PSS_SHA512,
        ]
    }
}

#[allow(deprecated)] // ring provider 无后量子算法，仅触发弃用提示
fn client_builder() -> rustls::ConfigBuilder<ClientConfig, rustls::WantsVerifier> {
    ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .expect("valid protocol versions")
}

fn tls_connector_no_verify() -> TlsConnector {
    let mut cfg = client_builder()
        .with_root_certificates(RootCertStore::empty())
        .with_no_client_auth();
    cfg.dangerous().set_certificate_verifier(Arc::new(NoVerify));
    cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
    TlsConnector::from(Arc::new(cfg))
}

fn tls_connector_verify() -> TlsConnector {
    let mut roots = RootCertStore::empty();
    for cert in rustls_native_certs::load_native_certs().certs {
        let _ = roots.add(cert);
    }
    let mut cfg = client_builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
    TlsConnector::from(Arc::new(cfg))
}

async fn tls_connect(ip: Ipv4Addr, sni: &str, verify: bool, timeout: Duration) -> io::Result<TlsStream<TcpStream>> {
    let fut = async {
        let raw = tcp_connect_timeout(ip, timeout).await?;
        let connector = if verify { tls_connector_verify() } else { tls_connector_no_verify() };
        let name = ServerName::try_from(sni.to_string())
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e.to_string()))?;
        connector
            .connect(name, raw)
            .await
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))
    };
    match tokio::time::timeout(timeout, fut).await {
        Ok(r) => r,
        Err(_) => Err(io::Error::new(io::ErrorKind::TimedOut, "tls timeout")),
    }
}

fn parse_status(buf: &[u8]) -> u16 {
    let s = String::from_utf8_lossy(&buf[..buf.len().min(32)]);
    s.split_whitespace().nth(1).and_then(|x| x.parse().ok()).unwrap_or(0)
}

fn cf_error_code(buf: &[u8]) -> u16 {
    let text = String::from_utf8_lossy(&buf[..buf.len().min(2048)]).to_lowercase();
    if let Some(pos) = text.find("error code:") {
        let rest = &text[pos + 11..];
        let digits: String = rest.chars().skip_while(|c| c.is_whitespace()).take_while(|c| c.is_ascii_digit()).take(4).collect();
        if digits.len() == 4 {
            return digits.parse().unwrap_or(0);
        }
    }
    0
}

fn parse_colo(buf: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(buf);
    for line in text.lines() {
        let s = line.trim_end_matches('\r').trim();
        if let Some(rest) = s.strip_prefix("colo=") {
            let colo: String = rest.chars().take_while(|c| !c.is_whitespace()).collect();
            if !colo.is_empty() {
                return Some(colo);
            }
        }
    }
    None
}

/// 一次 HTTPS 探测：返回 (elapsed_ms, Option<HTTP 状态码>, 读到的前 1KB, 是否拿到 colo)。
async fn https_once(
    ip: Ipv4Addr,
    sni: &str,
    verify: bool,
    timeout: Duration,
) -> io::Result<(f64, u16, Vec<u8>)> {
    let t0 = Instant::now();
    let fut = async {
        let mut tls = tls_connect(ip, sni, verify, timeout).await?;
        let req = format!(
            "GET /cdn-cgi/trace HTTP/1.1\r\nHost: {sni}\r\nUser-Agent: cf-pin\r\nConnection: close\r\n\r\n"
        );
        tls.write_all(req.as_bytes()).await?;
        tls.flush().await?;
        // 上游 recv(1024) 语义：首字节到达即停，不等整段响应。
        let mut buf = vec![0u8; 1024];
        let n = tls.read(&mut buf).await?;
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "empty response"));
        }
        buf.truncate(n);
        Ok((t0.elapsed().as_secs_f64() * 1000.0, parse_status(&buf), buf))
    };
    match tokio::time::timeout(timeout, fut).await {
        Ok(r) => r,
        Err(_) => Err(io::Error::new(io::ErrorKind::TimedOut, "https timeout")),
    }
}

async fn trace_colo(ip: Ipv4Addr) -> Option<String> {
    for _ in 0..2 {
        if let Ok((_, _, buf)) = https_once(ip, "cloudflare.com", false, Duration::from_secs(6)).await {
            if let Some(c) = parse_colo(&buf) {
                return Some(c);
            }
        }
    }
    None
}

async fn domain_p95(
    ip: Ipv4Addr,
    domain: String,
    params: ScanParams,
    cancel: CancellationToken,
) -> DomainStat {
    let mut samples: Vec<f64> = Vec::new();
    let mut blocked: u16 = 0;
    let start = Instant::now();
    let deadline = params.window;

    while start.elapsed() < deadline {
        if cancel.is_cancelled() {
            break;
        }
        let t0 = Instant::now();
        match https_once(ip, &domain, false, params.domain_timeout).await {
            Ok((ms, status, buf)) => {
                let code = cf_error_code(&buf);
                if status >= HTTP_BAD_STATUS || code != 0 {
                    blocked = if status != 0 { status } else { 403 };
                    samples.push(FINAL_TIMEOUT_MS);
                    break;
                }
                samples.push(ms);
            }
            Err(_) => {
                samples.push(FINAL_TIMEOUT_MS);
            }
        }
        let rest = params.interval.saturating_sub(t0.elapsed());
        if rest > Duration::ZERO && start.elapsed() + rest < deadline {
            tokio::select! {
                _ = tokio::time::sleep(rest) => {}
                _ = cancel.cancelled() => break,
            }
        }
    }

    if samples.is_empty() {
        return DomainStat { p50: FINAL_TIMEOUT_MS, p95: FINAL_TIMEOUT_MS, blocked: 0 };
    }
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    DomainStat {
        p50: percentile(&samples, 0.50),
        p95: percentile(&samples, 0.95),
        blocked,
    }
}

async fn measure_ip(
    ip: Ipv4Addr,
    colo: String,
    domains: Vec<String>,
    params: ScanParams,
    cancel: CancellationToken,
) -> IpResult {
    let sem = Arc::new(Semaphore::new(8));
    let mut handles = Vec::new();
    for d in domains {
        let sem = sem.clone();
        let params = params.clone();
        let cancel = cancel.clone();
        handles.push(tokio::spawn(async move {
            let _permit = sem.acquire_owned().await.ok();
            domain_p95(ip, d, params, cancel).await
        }));
    }
    let mut p50s = Vec::new();
    let mut p95s = Vec::new();
    let mut blocked = 0u16;
    for h in handles {
        if let Ok(stat) = h.await {
            if std::env::var("CFPIN_DEBUG_SCAN").is_ok() {
                eprintln!("    domain {ip} p50={:.0} p95={:.0} blocked={}", stat.p50, stat.p95, stat.blocked);
            }
            p50s.push(stat.p50);
            p95s.push(stat.p95);
            if stat.blocked != 0 && blocked == 0 {
                blocked = stat.blocked;
            }
        }
    }
    p50s.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let p50 = if p50s.is_empty() { FINAL_TIMEOUT_MS } else { p50s.iter().sum::<f64>() / p50s.len() as f64 };
    let p95 = p95s.iter().cloned().fold(0.0f64, f64::max);

    IpResult {
        ip,
        colo,
        p50,
        p95,
        blocked,
        reject: blocked != 0 || p95 >= P95_REJECT_MS,
    }
}

/// 写前安全校验：与上游 cmd_apply 的「证书校验 + http_probe 确认服务域名」一致。
pub async fn verify_for_hosts(ip_str: &str, domains: &[String]) -> Result<(), String> {
    let ip: Ipv4Addr = ip_str
        .parse()
        .map_err(|_| format!("IP 格式无效：{ip_str}"))?;
    for domain in domains {
        // 1) 证书 + 主机名校验
        let probe = https_once(ip, domain, true, Duration::from_secs(8)).await;
        match probe {
            Ok((_, status, body)) => {
                let code = cf_error_code(&body);
                if code != 0 {
                    return Err(format!(
                        "{ip_str} 域名 {domain} 返回 HTTP {} / CF {code}（不服务该域名）",
                        if status != 0 { status } else { 403 }
                    ));
                }
                if status >= HTTP_BAD_STATUS {
                    return Err(format!("{ip_str} 域名 {domain} 返回 HTTP {status}（不服务该域名）"));
                }
            }
            Err(e) => {
                return Err(format!("{ip_str} 域名 {domain} 证书或服务校验失败：{e}"));
            }
        }
        // 2) http_probe：再确认一次响应不为空且不为 4xx（上游允许 attempts=2）
        let confirm = https_once(ip, domain, false, Duration::from_secs(8)).await;
        match confirm {
            Ok((_, status, body)) => {
                let code = cf_error_code(&body);
                if code != 0 || status >= HTTP_BAD_STATUS || status == 0 {
                    return Err(format!(
                        "{ip_str} 域名 {domain} 确认服务失败（HTTP {status} / CF {code}）"
                    ));
                }
            }
            Err(e) => return Err(format!("{ip_str} 域名 {domain} 无法确认服务：{e}")),
        }
    }
    Ok(())
}


/// 动态候选池：上游默认两段 + 目标域名当前 DNS 解析 IP 所属 /16。
/// 原因：CF 会对不归属 zone 的边缘段回 403（error code 1034），目标域名实际可用的段随线路与时间变化，
/// 必须把域名当前官方 IP 所在的段纳入候选，否则默认两段可能被整段拒绝。
pub async fn build_candidates_dynamic(domains: &[String], full: bool) -> Vec<Ipv4Addr> {
    let mut out: Vec<u32> = Vec::new();

    for (cidr, every) in PRIORITY_RANGES {
        for s in subnets_24(cidr).iter().step_by(every as usize) {
            out.push(s + 1);
        }
    }

    let mut seeds: Vec<String> = domains.iter().filter(|d| d.contains("open-design.ai")).cloned().collect();
    if seeds.is_empty() {
        seeds = domains.iter().take(2).cloned().collect();
    }

    let mut found_n16: Vec<u32> = Vec::new();
    for d in seeds {
        for ip_str in resolve_domain(&d).await {
            if let Ok(v4) = ip_str.parse::<Ipv4Addr>() {
                let a = u32::from(v4);
                let n16 = a & 0xffff_0000;
                if !found_n16.contains(&n16) {
                    found_n16.push(n16);
                }
                let n24 = a & 0xffff_ff00;
                out.push(a);
                for off in [1u32, 2, 3, 10, 20] {
                    if (n24 | off) != a {
                        out.push(n24 | off);
                    }
                }
            }
        }
    }

    for n16 in &found_n16 {
        for sub in (0u32..256).step_by(2) {
            out.push(n16 | (sub << 8) | 1);
        }
    }

    if full {
        for cidr in CF_RANGES_V4 {
            if overlaps_priority(cidr) {
                continue;
            }
            for s in subnets_24(cidr).iter().step_by(16).take(32) {
                out.push(s + 1);
            }
        }
    }

    out.sort_unstable();
    out.dedup();
    out.into_iter().map(Ipv4Addr::from).collect()
}

/// 完整优选扫描：
/// 1) TCP 粗筛（并发 96，2 次尝试 1s 超时）→ 去掉 TCP 不通的 IP；
/// 2) 可用性预筛（主目标域名真实 SNI HTTPS，剔除返回 403/1034 的 IP）；
/// 3) 精测轮（每 IP × 5 域名，FINAL_WINDOW_S 窗口、超时记 999 计入 p95、p95 淘汰、p50 均值排序）。
pub async fn run_scan(
    domains: Vec<String>,
    params: ScanParams,
    cancel: CancellationToken,
    tx: mpsc::UnboundedSender<ScanEvent>,
) -> Vec<IpResult> {
    let cands = build_candidates_dynamic(&domains, params.full).await;
    let coarse_total = cands.len();

    let tcp_sem = Arc::new(Semaphore::new(96));
    let (rtt_tx, mut rtt_rx) = mpsc::unbounded_channel();
    let mut handles = Vec::new();
    for ip in cands {
        let sem = tcp_sem.clone();
        let rtt_tx = rtt_tx.clone();
        let cancel = cancel.clone();
        handles.push(tokio::spawn(async move {
            let _permit = sem.acquire_owned().await.ok();
            if cancel.is_cancelled() {
                let _ = rtt_tx.send(None);
                return;
            }
            let rtt = tcp_rtt(ip).await.map(|r| (ip, r));
            let _ = rtt_tx.send(rtt);
        }));
    }
    drop(rtt_tx);

    let mut hits: Vec<(Ipv4Addr, f64)> = Vec::new();
    let mut tested = 0usize;
    let mut last_emit = Instant::now();
    while let Some(item) = rtt_rx.recv().await {
        if let Some(pair) = item {
            hits.push(pair);
        }
        tested += 1;
        if last_emit.elapsed().as_millis() >= 200 || tested == coarse_total {
            let _ = tx.send(ScanEvent { total_ips: coarse_total, tested_ips: tested, accepted: Vec::new() });
            last_emit = Instant::now();
        }
    }
    for h in handles {
        let _ = h.await;
    }
    if cancel.is_cancelled() {
        return Vec::new();
    }
    hits.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));

    // 可用性预筛
    let main_host = domains
        .iter()
        .find(|d| d.contains("open-design.ai"))
        .cloned()
        .unwrap_or_else(|| domains.first().cloned().unwrap_or_else(|| "cloudflare.com".into()));
    let pre_sem = Arc::new(Semaphore::new(32));
    let mut pre_handles = Vec::new();
    for (ip, _) in hits {
        let sem = pre_sem.clone();
        let cancel = cancel.clone();
        let host = main_host.clone();
        pre_handles.push(tokio::spawn(async move {
            let _permit = sem.acquire_owned().await.ok();
            if cancel.is_cancelled() {
                return None;
            }
            let r = https_once(ip, &host, false, Duration::from_millis(2500)).await;
            if std::env::var("CFPIN_DEBUG_SCAN").is_ok() && ip.octets()[1] == 21 {
                match &r {
                    Ok((ms, st, buf)) => eprintln!("  [pre] {ip} st={st} code={} {ms:.0}ms", cf_error_code(buf)),
                    Err(e) => eprintln!("  [pre] {ip} ERR {e}"),
                }
            }
            match r {
                Ok((ms, st, buf)) if st == 200 && cf_error_code(&buf) == 0 => {
                    Some((ip, ms, parse_colo(&buf)))
                }
                _ => None,
            }
        }));
    }
    let mut serviceable: Vec<(Ipv4Addr, f64, Option<String>)> = Vec::new();
    for h in pre_handles {
        if let Ok(Some(item)) = h.await {
            serviceable.push(item);
        }
    }
    if cancel.is_cancelled() {
        return Vec::new();
    }
    serviceable.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    eprintln!("[dbg] coarse hits={}, serviceable={}", coarse_total, serviceable.len());
    serviceable.truncate(params.n_final);

    let final_pool: Vec<(Ipv4Addr, String)> = serviceable
        .into_iter()
        .map(|(ip, _, colo)| (ip, colo.unwrap_or_else(|| "?".to_string())))
        .collect();
    let pool_len = final_pool.len();
    if pool_len == 0 {
        return Vec::new();
    }

    // 精测轮（全部入围 IP 并行，各自独立窗口）
    let ip_sem = Arc::new(Semaphore::new(params.domain_workers));
    let (done_tx, mut done_rx) = mpsc::unbounded_channel();
    let mut tasks = Vec::new();
    for (ip, colo) in final_pool {
        let sem = ip_sem.clone();
        let params = params.clone();
        let domains = domains.clone();
        let cancel = cancel.clone();
        let done_tx = done_tx.clone();
        tasks.push(tokio::spawn(async move {
            let _permit = sem.acquire_owned().await.ok();
            if cancel.is_cancelled() {
                let _ = done_tx.send(None);
                return;
            }
            let res = measure_ip(ip, colo, domains, params, cancel).await;
            if std::env::var("CFPIN_DEBUG_SCAN").is_ok() {
                eprintln!("[dbg] {} colo={} p50={:.0} p95={:.0} blocked={} reject={}", res.ip, res.colo, res.p50, res.p95, res.blocked, res.reject);
            }
            let _ = done_tx.send(Some(res));
        }));
    }
    drop(done_tx);

    let mut finished_count = 0usize;
    let mut accepted: Vec<IpResult> = Vec::new();
    while let Some(item) = done_rx.recv().await {
        finished_count += 1;
        if let Some(res) = item {
            if res.blocked == 0 {
                accepted.push(res);
                sort_results(&mut accepted);
            }
        }
        if last_emit.elapsed().as_millis() >= 150 || finished_count == pool_len {
            let _ = tx.send(ScanEvent {
                total_ips: pool_len,
                tested_ips: finished_count,
                accepted: accepted.clone(),
            });
            last_emit = Instant::now();
        }
        if cancel.is_cancelled() {
            break;
        }
    }

    if cancel.is_cancelled() {
        for t in tasks {
            t.abort();
        }
        return accepted;
    }

    for t in tasks {
        let _ = t.await;
    }
    sort_results(&mut accepted);
    let _ = tx.send(ScanEvent {
        total_ips: pool_len,
        tested_ips: pool_len,
        accepted: accepted.clone(),
    });
    accepted
}


/// 排序口径（与上游 run_domain_round / scan_verified 一致）：
/// blocked 由调用方先行排除；p95 未触 999 的合格组在前、按 p50 升序；
/// p95 触 999 的降级组垫底（上游仅在合格候选不足时才降级选用）。
fn sort_results(list: &mut Vec<IpResult>) {
    list.sort_by(|a, b| {
        (a.reject as u8)
            .cmp(&(b.reject as u8))
            .then(a.p50.partial_cmp(&b.p50).unwrap_or(std::cmp::Ordering::Equal))
            .then(a.p95.partial_cmp(&b.p95).unwrap_or(std::cmp::Ordering::Equal))
    });
}

/// 快速测一次当前线路（5 个样本，1.5s 超时，真实 SNI），用于「当前线路」初始与监控刷新。
pub async fn quick_measure(ip_str: &str, domain: &str) -> (f64, f64) {
    let ip: Ipv4Addr = match ip_str.parse() {
        Ok(v) => v,
        Err(_) => return (FINAL_TIMEOUT_MS, FINAL_TIMEOUT_MS),
    };
    let mut samples = Vec::new();
    for _ in 0..5 {
        match https_once(ip, domain, false, Duration::from_millis(1500)).await {
            Ok((ms, status, buf)) => {
                if status >= HTTP_BAD_STATUS || cf_error_code(&buf) != 0 {
                    samples.push(FINAL_TIMEOUT_MS);
                } else {
                    samples.push(ms);
                }
            }
            Err(_) => samples.push(FINAL_TIMEOUT_MS),
        }
    }
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    (percentile(&samples, 0.5), percentile(&samples, 0.95))
}

pub async fn trace_colo_pub(ip_str: &str) -> String {
    if let Ok(ip) = ip_str.parse::<Ipv4Addr>() {
        trace_colo(ip).await.unwrap_or_else(|| "—".to_string())
    } else {
        "—".to_string()
    }
}

fn is_fake_ip(v4: &Ipv4Addr) -> bool {
    // 198.18.0.0/15 为 RFC2544 / Clash Fake-IP 段
    v4.octets()[0] == 198 && (v4.octets()[1] == 18 || v4.octets()[1] == 19)
}

fn decode_chunked(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut cur = body;
    while !cur.is_empty() {
        let pos = match cur.windows(2).position(|w| w == b"\r\n") {
            Some(p) => p,
            None => break,
        };
        let hex = String::from_utf8_lossy(&cur[..pos]);
        let hex = hex.split(';').next().unwrap_or("0").trim();
        let n = match usize::from_str_radix(hex, 16) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        let start = pos + 2;
        if start + n > cur.len() {
            break;
        }
        out.extend_from_slice(&cur[start..start + n]);
        cur = &cur[(start + n + 2).min(cur.len())..];
    }
    out
}

/// 通过 IP 直连公共 DoH 取真实 A 记录，绕过本机 Fake-IP DNS（198.18.x）。
async fn doh_query(url_ip: &str, sni: &str, domain: &str) -> Vec<String> {
    let ip: Ipv4Addr = match url_ip.parse() {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    let fut = async {
        let mut tls = tls_connect(ip, sni, false, Duration::from_secs(5)).await.ok()?;
        let req = format!(
            "GET /dns-query?name={domain}&type=A HTTP/1.0\r\nHost: {sni}\r\nAccept: application/dns-json\r\nConnection: close\r\n\r\n"
        );
        tls.write_all(req.as_bytes()).await.ok()?;
        let _ = tls.flush().await;
        let mut buf = Vec::with_capacity(4096);
        let mut chunk = [0u8; 2048];
        loop {
            match tokio::time::timeout(Duration::from_secs(5), tls.read(&mut chunk)).await {
                Ok(Ok(0)) => break,
                Ok(Ok(n)) => {
                    buf.extend_from_slice(&chunk[..n]);
                    if buf.len() > 32768 {
                        break;
                    }
                }
                _ => break,
            }
        }
        let sep = buf.windows(4).position(|w| w == b"\r\n\r\n")?;
        let header = String::from_utf8_lossy(&buf[..sep]).to_lowercase();
        let mut body = buf[sep + 4..].to_vec();
        if header.contains("transfer-encoding: chunked") {
            body = decode_chunked(&body);
        }
        let v: serde_json::Value = serde_json::from_slice(&body).ok()?;
        let mut out = Vec::new();
        if let Some(ans) = v.get("Answer").and_then(|a| a.as_array()) {
            for item in ans {
                if item.get("type").and_then(|t| t.as_u64()) == Some(1) {
                    if let Some(d) = item.get("data").and_then(|d| d.as_str()) {
                        if let Ok(v4) = d.parse::<Ipv4Addr>() {
                            if !is_fake_ip(&v4) && !out.contains(&d.to_string()) {
                                out.push(d.to_string());
                            }
                        }
                    }
                }
            }
        }
        Some(out)
    };
    tokio::time::timeout(Duration::from_secs(8), fut).await.ok().flatten().unwrap_or_default()
}

pub async fn resolve_domain(domain: &str) -> Vec<String> {
    // 1) 阿里 DoH（国内直连快）→ 2) Cloudflare DoH（1.1.1.1）→ 3) 系统 DNS（过滤 Fake-IP）
    let a = doh_query("223.5.5.5", "dns.alidns.com", domain).await;
    if !a.is_empty() {
        return a;
    }
    let b = doh_query("1.1.1.1", "cloudflare-dns.com", domain).await;
    if !b.is_empty() {
        return b;
    }
    match tokio::time::timeout(Duration::from_secs(3), tokio::net::lookup_host((domain, 443))).await {
        Ok(Ok(iter)) => {
            let mut out: Vec<String> = Vec::new();
            for sa in iter {
                if let IpAddr::V4(v4) = sa.ip() {
                    if is_fake_ip(&v4) {
                        continue;
                    }
                    let s = v4.to_string();
                    if !out.contains(&s) {
                        out.push(s);
                    }
                }
            }
            out
        }
        _ => Vec::new(),
    }
}

/// 检测系统 DNS 是否被 Fake-IP 劫持（198.18.x），用于在界面提示 TUN/代理接管。
pub fn detect_fake_ip_dns() -> Vec<String> {
    use std::net::ToSocketAddrs;
    let mut hits = Vec::new();
    if let Ok(it) = ("open-design.ai", 443).to_socket_addrs() {
        for sa in it {
            if let IpAddr::V4(v4) = sa.ip() {
                if is_fake_ip(&v4) {
                    hits.push(v4.to_string());
                }
            }
        }
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidates_quick_matches_256() {
        let c = build_candidates(true);
        assert_eq!(c.len(), 256);
        assert_eq!(c[0], Ipv4Addr::new(104, 26, 0, 1));
        assert!(c.contains(&Ipv4Addr::new(162, 159, 0, 1)));
    }

    #[test]
    fn candidates_full_no_duplicates() {
        let c = build_candidates(false);
        let mut dedup = c.clone();
        dedup.sort();
        dedup.dedup();
        assert_eq!(c.len(), dedup.len());
    }

    #[test]
    fn percentile_interpolation() {
        let v = vec![10.0, 20.0, 30.0, 40.0];
        assert!((percentile(&v, 0.5) - 25.0).abs() < 1e-9);
    }

    #[test]
    fn parses_cf_errors_and_colo() {
        assert_eq!(cf_error_code(b"HTTP/1.1 403 Forbidden\r\n\r\nerror code: 1034\n"), 1034);
        assert_eq!(cf_error_code(b"HTTP/1.1 200 OK\r\n\r\ncolo=HKG\n"), 0);
        assert_eq!(parse_colo(b"fl=1\ncolo=HKG\n"), Some("HKG".to_string()));
        assert_eq!(parse_status(b"HTTP/1.1 200 OK"), 200);
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "真实外网测速冒烟测试，手动运行"]
    async fn real_scan_smoke() {
        let domains: Vec<String> = crate::hosts::DEFAULT_DOMAINS.iter().map(|s| s.to_string()).collect();
        let params = ScanParams {
            window: Duration::from_secs(6),
            n_final: 10,
            domain_workers: 10,
            ..ScanParams::default()
        };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let drain = tokio::spawn(async move { while rx.recv().await.is_some() {} });
        let t0 = Instant::now();
        let cancel = CancellationToken::new();
        let result = run_scan(domains.clone(), params, cancel, tx).await;
        let _ = drain.await;
        println!("scan took {:?}, candidates {}", t0.elapsed(), result.len());
        for r in result.iter().take(10) {
            println!("  {} colo={} p50={:.0} p95={:.0} reject={}", r.ip, r.colo, r.p50, r.p95, r.reject);
        }
        assert!(!result.is_empty(), "真实扫描没有产出候选");
        let mut verified = 0;
        for r in result.iter().take(4) {
            if verify_for_hosts(&r.ip.to_string(), &domains).await.is_ok() {
                verified += 1;
            }
        }
        println!("verified count: {verified}");
        assert!(verified > 0, "至少应有一个候选通过证书与服务校验");
    }
}
