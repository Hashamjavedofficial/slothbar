//! Graphics adapters and the readings their drivers give to Windows.
//!
//! These are the sources that Task Manager uses. They need no vendor library.
#![allow(unsafe_code)]

use std::io;

use windows::Wdk::Graphics::Direct3D::{
    D3DKMT_ADAPTER_PERFDATA, D3DKMT_ADAPTER_PERFDATACAPS, D3DKMT_ADAPTERADDRESS,
    D3DKMT_ADAPTERTYPE, D3DKMT_CLOSEADAPTER, D3DKMT_NODE_PERFDATA, D3DKMT_OPENADAPTERFROMLUID,
    D3DKMT_QUERYADAPTERINFO, D3DKMTCloseAdapter, D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo,
    KMTQAITYPE_ADAPTERADDRESS, KMTQAITYPE_ADAPTERPERFDATA, KMTQAITYPE_ADAPTERPERFDATA_CAPS,
    KMTQAITYPE_ADAPTERTYPE, KMTQAITYPE_NODEPERFDATA, KMTQUERYADAPTERINFOTYPE,
};
use windows::Win32::Foundation::LUID;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
};

/// Identifies an adapter until the next restart or driver change, as performance counters do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Luid {
    /// High part.
    pub high: u32,
    /// Low part.
    pub low: u32,
}

/// What Windows says about the place of an adapter in a laptop with two of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hybrid {
    /// The power-saving one.
    Integrated,
    /// The fast one, which Windows switches off when nothing uses it.
    Discrete,
}

/// A physical graphics adapter.
#[derive(Clone, Debug)]
pub struct Adapter {
    /// Identity in this session.
    pub luid: Luid,
    /// Display name.
    pub name: String,
    /// PCI vendor.
    pub vendor: u32,
    /// PCI device, subsystem and revision.
    pub model: [u32; 3],
    /// PCI bus, device and function.
    pub address: Option<[u32; 3]>,
    /// Dedicated memory in bytes.
    pub dedicated_memory: u64,
    /// The role in a laptop with two adapters.
    pub hybrid: Option<Hybrid>,
}

/// Live readings of an adapter. A missing value is one the driver does not give.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Performance {
    /// Degrees Celsius.
    pub temperature: Option<f32>,
    /// Fan speed. Zero means that the fan stands still.
    pub fan_rpm: Option<u32>,
    /// Clock of the first engine, which renders graphics, in hertz.
    pub clock_hz: Option<u64>,
}

/// The list of adapters.
pub struct Adapters {
    factory: IDXGIFactory1,
}

// SAFETY: DXGI factories may be used from any thread, and `Adapters` is not `Sync`.
unsafe impl Send for Adapters {}

impl Adapters {
    /// Opens the list.
    ///
    /// # Errors
    ///
    /// Returns an error if Windows has no graphics support, as on some servers.
    pub fn open() -> io::Result<Self> {
        // SAFETY: has no preconditions.
        let factory = unsafe { CreateDXGIFactory1() }.map_err(super::error)?;
        Ok(Self { factory })
    }

    /// Whether an adapter was added, removed or restarted since [`Adapters::open`]. Open a new
    /// list then.
    #[must_use]
    pub fn is_outdated(&self) -> bool {
        // SAFETY: the factory is alive.
        !unsafe { self.factory.IsCurrent() }.as_bool()
    }

    /// The physical adapters. Software renderers and virtual displays are left out.
    #[must_use]
    pub fn list(&self) -> Vec<Adapter> {
        let mut found = Vec::new();
        for index in 0.. {
            // SAFETY: the factory is alive. The call fails after the last adapter.
            let Ok(adapter) = (unsafe { self.factory.EnumAdapters1(index) }) else {
                break;
            };
            // SAFETY: the adapter is alive.
            let Ok(description) = (unsafe { adapter.GetDesc1() }) else {
                continue;
            };
            if description.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0.cast_unsigned() != 0 {
                continue;
            }
            let luid = Luid {
                high: description.AdapterLuid.HighPart.cast_unsigned(),
                low: description.AdapterLuid.LowPart,
            };
            let kernel = Kernel::open(luid);
            let kind = kernel
                .as_ref()
                .and_then(|kernel| {
                    kernel.query(KMTQAITYPE_ADAPTERTYPE, D3DKMT_ADAPTERTYPE::default())
                })
                // SAFETY: every bit pattern is a valid number.
                .map_or(0, |kind| unsafe { kind.Anonymous.Value });
            // Bits of D3DKMT_ADAPTERTYPE.
            const SOFTWARE: u32 = 1 << 2;
            const HYBRID_DISCRETE: u32 = 1 << 4;
            const HYBRID_INTEGRATED: u32 = 1 << 5;
            const INDIRECT_DISPLAY: u32 = 1 << 6;
            if kind & (SOFTWARE | INDIRECT_DISPLAY) != 0 {
                continue;
            }
            let address = kernel.as_ref().and_then(|kernel| {
                kernel.query(KMTQAITYPE_ADAPTERADDRESS, D3DKMT_ADAPTERADDRESS::default())
            });
            found.push(Adapter {
                luid,
                name: super::text(&description.Description),
                vendor: description.VendorId,
                model: [
                    description.DeviceId,
                    description.SubSysId,
                    description.Revision,
                ],
                address: address
                    .map(|place| [place.BusNumber, place.DeviceNumber, place.FunctionNumber]),
                dedicated_memory: description.DedicatedVideoMemory as u64,
                hybrid: if kind & HYBRID_DISCRETE != 0 {
                    Some(Hybrid::Discrete)
                } else if kind & HYBRID_INTEGRATED != 0 {
                    Some(Hybrid::Integrated)
                } else {
                    None
                },
            });
        }
        found
    }
}

/// Reads temperature, fan and clock from the driver, or `None` if the adapter is gone.
#[must_use]
pub fn performance(luid: Luid) -> Option<Performance> {
    let kernel = Kernel::open(luid)?;
    let data = kernel.query(
        KMTQAITYPE_ADAPTERPERFDATA,
        D3DKMT_ADAPTER_PERFDATA::default(),
    );
    // A speed of zero only means something if the driver knows of a fan.
    let has_fan = kernel
        .query(
            KMTQAITYPE_ADAPTERPERFDATA_CAPS,
            D3DKMT_ADAPTER_PERFDATACAPS::default(),
        )
        .is_some_and(|caps| caps.MaxFanRPM > 0);
    let node = kernel.query(KMTQAITYPE_NODEPERFDATA, D3DKMT_NODE_PERFDATA::default());
    Some(Performance {
        temperature: data
            .map(|data| data.Temperature as f32 / 10.0)
            .filter(|celsius| *celsius > 0.0),
        fan_rpm: data
            .map(|data| data.FanRPM)
            .filter(|rpm| has_fan || *rpm > 0),
        clock_hz: node.map(|node| node.Frequency).filter(|hertz| *hertz > 0),
    })
}

/// An adapter opened in the graphics kernel.
struct Kernel(u32);

impl Kernel {
    fn open(luid: Luid) -> Option<Self> {
        let mut open = D3DKMT_OPENADAPTERFROMLUID {
            AdapterLuid: LUID {
                HighPart: luid.high.cast_signed(),
                LowPart: luid.low,
            },
            hAdapter: 0,
        };
        // SAFETY: the structure is initialized and writable.
        unsafe { D3DKMTOpenAdapterFromLuid(&mut open) }
            .is_ok()
            .then_some(Self(open.hAdapter))
    }

    /// Asks for one kind of information. `T` must be the structure that `kind` is documented to
    /// use, which every caller in this module can be checked for at a glance.
    fn query<T: Copy>(&self, kind: KMTQUERYADAPTERINFOTYPE, mut value: T) -> Option<T> {
        let mut query = D3DKMT_QUERYADAPTERINFO {
            hAdapter: self.0,
            Type: kind,
            pPrivateDriverData: (&raw mut value).cast(),
            PrivateDriverDataSize: size_of::<T>() as u32,
        };
        // SAFETY: the adapter is open, and Windows writes at most the stated size into `value`.
        unsafe { D3DKMTQueryAdapterInfo(&mut query) }
            .is_ok()
            .then_some(value)
    }
}

impl Drop for Kernel {
    fn drop(&mut self) {
        // SAFETY: closes a handle that is open and has one owner.
        let _ = unsafe { D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: self.0 }) };
    }
}
