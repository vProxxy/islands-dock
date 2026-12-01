//! PC temperatures for the TEMP widget.
//!
//! The GPU temperature comes from NVIDIA's NVML (see `gamemode`). Windows has no normal-user
//! API for the CPU temperature, so we try, in order:
//!   1. LibreHardwareMonitor / OpenHardwareMonitor, which publish their sensors over WMI
//!      (`root\LibreHardwareMonitor`, `root\OpenHardwareMonitor`) while they're running;
//!   2. the ACPI thermal zone (`root\WMI` MSAcpi_ThermalZoneTemperature), which often needs
//!      admin rights or reports a made-up fixed number (those are rejected);
//!   3. nothing — the widget then shows the GPU on its own.
//!
//! All of that runs on one background thread that keeps its WMI connection open and polls every
//! two seconds while the dock is asking. `latest()` only reads the cached numbers, so the UI
//! never waits on WMI.
#![allow(unsafe_op_in_unsafe_fn)]

use std::sync::{Mutex, Once};
use std::time::{Duration, Instant};
use windows::core::{BSTR, PCWSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
    EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Variant::{VariantClear, VariantToDouble, VariantToStringAlloc, VARIANT};
use windows::Win32::System::Wmi::{
    IEnumWbemClassObject, IWbemClassObject, IWbemLocator, IWbemServices, WbemLocator, WBEM_FLAG_FORWARD_ONLY,
    WBEM_FLAG_RETURN_IMMEDIATELY,
};

#[derive(Clone, Copy, Default, Debug)]
pub struct Temps {
    /// °C, when some CPU source works.
    pub cpu: Option<f64>,
    /// °C, NVIDIA cards only.
    pub gpu: Option<f64>,
}

static CACHE: Mutex<Temps> = Mutex::new(Temps { cpu: None, gpu: None });
static LAST_ASK: Mutex<Option<Instant>> = Mutex::new(None);
static START: Once = Once::new();

const POLL: Duration = Duration::from_secs(2);
/// Stop polling when nobody has asked for this long (widget turned off, panel closed, …).
const IDLE_AFTER: Duration = Duration::from_secs(10);
/// How long to wait before trying the CPU sources again when none of them worked.
const REPROBE: Duration = Duration::from_secs(30);

/// The most recent temperatures. Starts the background reader on first use; never blocks.
pub fn latest() -> Temps {
    *LAST_ASK.lock().unwrap() = Some(Instant::now());
    START.call_once(|| {
        let _ = std::thread::Builder::new().name("temps".into()).spawn(poll_loop);
    });
    *CACHE.lock().unwrap()
}

fn poll_loop() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mut cpu = CpuReader::default();
    loop {
        let wanted = LAST_ASK.lock().unwrap().is_some_and(|t| t.elapsed() < IDLE_AFTER);
        if wanted {
            let t = Temps { cpu: cpu.read(), gpu: crate::gamemode::gpu_temp() };
            *CACHE.lock().unwrap() = t;
        }
        std::thread::sleep(POLL);
    }
}

// ---------- CPU sources ----------

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Libre,
    Open,
    Acpi,
}

impl Kind {
    pub fn namespace(self) -> &'static str {
        match self {
            Kind::Libre => r"ROOT\LibreHardwareMonitor",
            Kind::Open => r"ROOT\OpenHardwareMonitor",
            Kind::Acpi => r"ROOT\WMI",
        }
    }
    fn query(self) -> &'static str {
        match self {
            Kind::Libre | Kind::Open => "SELECT Name, Identifier, Value FROM Sensor WHERE SensorType='Temperature'",
            Kind::Acpi => "SELECT CurrentTemperature FROM MSAcpi_ThermalZoneTemperature",
        }
    }
}

const ORDER: [Kind; 3] = [Kind::Libre, Kind::Open, Kind::Acpi];

#[derive(Default)]
struct CpuReader {
    locator: Option<IWbemLocator>,
    /// The source that worked last time, with its open connection.
    source: Option<(Kind, IWbemServices)>,
    next_probe: Option<Instant>,
}

impl CpuReader {
    fn read(&mut self) -> Option<f64> {
        if let Some((kind, svc)) = &self.source {
            if let Some(t) = read_cpu(svc, *kind) {
                return Some(t);
            }
            // The app was closed or the sensor went away; look again (now, and then every so often).
            self.source = None;
        }
        if self.next_probe.is_some_and(|t| Instant::now() < t) {
            return None;
        }
        for kind in ORDER {
            let Some(svc) = self.connect(kind) else { continue };
            if let Some(t) = read_cpu(&svc, kind) {
                self.source = Some((kind, svc));
                self.next_probe = None;
                return Some(t);
            }
        }
        self.next_probe = Some(Instant::now() + REPROBE);
        None
    }

    fn connect(&mut self, kind: Kind) -> Option<IWbemServices> {
        unsafe {
            if self.locator.is_none() {
                self.locator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).ok();
            }
            connect(self.locator.as_ref()?, kind.namespace())
        }
    }
}

/// Opens a local WMI namespace. `None` if it doesn't exist or we aren't allowed in.
pub unsafe fn connect(locator: &IWbemLocator, namespace: &str) -> Option<IWbemServices> {
    let empty = BSTR::new();
    let svc = locator
        .ConnectServer(&BSTR::from(namespace), &empty, &empty, &empty, 0, &empty, None)
        .ok()?;
    CoSetProxyBlanket(
        &svc,
        RPC_C_AUTHN_WINNT,
        RPC_C_AUTHZ_NONE,
        PCWSTR::null(),
        RPC_C_AUTHN_LEVEL_CALL,
        RPC_C_IMP_LEVEL_IMPERSONATE,
        None,
        EOAC_NONE,
    )
    .ok()?;
    Some(svc)
}

#[cfg(test)]
fn new_locator() -> Option<IWbemLocator> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).ok()
    }
}

/// One reading from a source, already sanity-checked. `None` when it gives nothing believable.
pub fn read_cpu(svc: &IWbemServices, kind: Kind) -> Option<f64> {
    let rows = unsafe { query(svc, kind.query()) }?;
    match kind {
        Kind::Libre | Kind::Open => {
            let sensors: Vec<(String, String, f64)> = rows
                .iter()
                .filter_map(|o| unsafe {
                    Some((prop_string(o, "Name")?, prop_string(o, "Identifier")?, prop_f64(o, "Value")?))
                })
                .collect();
            pick_cpu(&sensors)
        }
        Kind::Acpi => rows
            .iter()
            .filter_map(|o| unsafe { prop_f64(o, "CurrentTemperature") })
            .filter_map(acpi_celsius)
            .reduce(f64::max),
    }
}

unsafe fn query(svc: &IWbemServices, wql: &str) -> Option<Vec<IWbemClassObject>> {
    let en: IEnumWbemClassObject = svc
        .ExecQuery(
            &BSTR::from("WQL"),
            &BSTR::from(wql),
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            None,
        )
        .ok()?;
    let mut out = Vec::new();
    loop {
        let mut row = [None];
        let mut got = 0u32;
        // 2 s per row at most, so a stuck provider can't hang the reader thread forever.
        let hr = en.Next(2000, &mut row, &mut got);
        if hr.is_err() {
            return if out.is_empty() { None } else { Some(out) };
        }
        match row[0].take() {
            Some(o) if got == 1 => out.push(o),
            _ => break,
        }
    }
    Some(out)
}

unsafe fn prop(o: &IWbemClassObject, name: &str) -> Option<VARIANT> {
    let name = windows::core::HSTRING::from(name);
    let mut v = VARIANT::default();
    o.Get(&name, 0, &mut v, None, None).ok()?;
    Some(v)
}

unsafe fn prop_f64(o: &IWbemClassObject, name: &str) -> Option<f64> {
    let mut v = prop(o, name)?;
    let r = VariantToDouble(&v).ok();
    let _ = VariantClear(&mut v);
    r.filter(|x| x.is_finite())
}

unsafe fn prop_string(o: &IWbemClassObject, name: &str) -> Option<String> {
    let mut v = prop(o, name)?;
    let r = VariantToStringAlloc(&v).ok().map(|p| {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    });
    let _ = VariantClear(&mut v);
    r
}

// ---------- picking the right number (pure, tested below) ----------

/// From Libre/OpenHardwareMonitor temperature sensors (name, identifier, °C), the CPU's
/// temperature: the package / Tctl reading when there is one, else the hottest core.
pub fn pick_cpu(sensors: &[(String, String, f64)]) -> Option<f64> {
    let cpu: Vec<&(String, String, f64)> = sensors
        .iter()
        .filter(|(name, id, t)| {
            let id = id.to_ascii_lowercase();
            let name = name.to_ascii_lowercase();
            // "/intelcpu/0/temperature/0", "/amdcpu/0/temperature/2"
            id.contains("cpu/")
                && !name.contains("distance") // "Distance to TjMax" is a gap, not a temperature
                && plausible(*t)
        })
        .collect();
    let named = |words: &[&str]| {
        cpu.iter()
            .filter(|(name, _, _)| {
                let n = name.to_ascii_lowercase();
                words.iter().any(|w| n.contains(w))
            })
            .map(|s| s.2)
            .reduce(f64::max)
    };
    named(&["package", "tctl", "tdie"])
        .or_else(|| named(&["core max", "core average"]))
        .or_else(|| cpu.iter().map(|s| s.2).reduce(f64::max))
}

/// MSAcpi_ThermalZoneTemperature is in tenths of a kelvin. Many PCs report a fixed placeholder
/// (27.85 °C, 20.05 °C, 0 °C…) instead of a real sensor; those come back as `None`.
pub fn acpi_celsius(raw: f64) -> Option<f64> {
    const BOGUS: [f64; 4] = [2732.0, 2932.0, 3000.0, 3010.0];
    if BOGUS.iter().any(|b| (raw - b).abs() < 0.5) {
        return None;
    }
    let c = raw / 10.0 - 273.15;
    (c > 20.0 && c < 110.0).then_some((c * 10.0).round() / 10.0)
}

fn plausible(t: f64) -> bool {
    t.is_finite() && t > 5.0 && t < 125.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(name: &str, id: &str, t: f64) -> (String, String, f64) {
        (name.into(), id.into(), t)
    }

    #[test]
    fn prefers_package_and_skips_distance() {
        let sensors = vec![
            s("Core #1", "/intelcpu/0/temperature/0", 55.0),
            s("Core #2", "/intelcpu/0/temperature/1", 61.0),
            s("CPU Package", "/intelcpu/0/temperature/4", 63.0),
            s("Core #1 Distance to TjMax", "/intelcpu/0/temperature/6", 45.0),
            s("GPU Core", "/gpu-nvidia/0/temperature/0", 70.0),
            s("Temperature #1", "/nvme/0/temperature/0", 40.0),
        ];
        assert_eq!(pick_cpu(&sensors), Some(63.0));
    }

    #[test]
    fn amd_tctl_then_hottest_core() {
        let amd = vec![s("Core (Tctl/Tdie)", "/amdcpu/0/temperature/2", 71.5), s("CCD1 (Tdie)", "/amdcpu/0/temperature/3", 68.0)];
        assert_eq!(pick_cpu(&amd), Some(71.5));
        let cores = vec![s("Core #1", "/intelcpu/0/temperature/0", 50.0), s("Core #2", "/intelcpu/0/temperature/1", 58.0)];
        assert_eq!(pick_cpu(&cores), Some(58.0));
        let none = vec![s("GPU Core", "/gpu-nvidia/0/temperature/0", 70.0)];
        assert_eq!(pick_cpu(&none), None);
    }

    #[test]
    fn acpi_rejects_placeholders() {
        assert_eq!(acpi_celsius(3010.0), None); // the classic fake 27.85 °C
        assert_eq!(acpi_celsius(2732.0), None); // 0 °C
        assert_eq!(acpi_celsius(1000.0), None);
        assert_eq!(acpi_celsius(3232.0), Some(50.1)); // 323.2 K
        assert_eq!(acpi_celsius(3331.5), Some(60.0));
    }

    /// Read-only check on the real PC: `cargo test temps::tests::live -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live() {
        println!("GPU: {:?}", crate::gamemode::gpu_temp());
        let loc = new_locator().expect("WMI locator");
        for kind in ORDER {
            let svc = unsafe { connect(&loc, kind.namespace()) };
            let reading = svc.as_ref().and_then(|s| read_cpu(s, kind));
            println!("{:?} ({}): connected={} cpu={:?}", kind, kind.namespace(), svc.is_some(), reading);
        }
        let mut r = CpuReader::default();
        println!("CpuReader picks: {:?}", r.read());
        // The background reader: first call returns at once (empty), a later one has numbers.
        let t0 = Instant::now();
        println!("latest() first: {:?} in {:?}", latest(), t0.elapsed());
        std::thread::sleep(Duration::from_millis(2500));
        let t0 = Instant::now();
        println!("latest() later: {:?} in {:?}", latest(), t0.elapsed());
    }
}
