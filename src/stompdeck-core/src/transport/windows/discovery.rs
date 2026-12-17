// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — Win32 serial port discovery
// Copyright (C) 2026 Micca Dev
//
// Lists the serial ports Windows knows about, with the USB ids and description of each, so the
// unit's port can be recognised. No port is opened.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::mem::size_of;
use std::ptr;

use super::ffi::{self, Guid, HDEVINFO, HKEY, INVALID_HANDLE_VALUE, SpDevinfoData};
use super::{from_wide, reg_string, wide};
use crate::transport::{PortCandidate, Result, is_rp360, parse_usb_ids};

/// Setup class "Ports" for COM and LPT ports, {4D36E978-E325-11CE-BFC1-08002BE10318}.
const GUID_DEVCLASS_PORTS: Guid = Guid {
    data1: 0x4D36_E978,
    data2: 0xE325,
    data3: 0x11CE,
    data4: [0xBF, 0xC1, 0x08, 0x00, 0x2B, 0xE1, 0x03, 0x18],
};
/// Setup class "Modem", {4D36E96D-E325-11CE-BFC1-08002BE10318}.
const GUID_DEVCLASS_MODEM: Guid = Guid {
    data1: 0x4D36_E96D,
    data2: 0xE325,
    data3: 0x11CE,
    data4: [0xBF, 0xC1, 0x08, 0x00, 0x2B, 0xE1, 0x03, 0x18],
};

/// The present devices of a setup class, destroyed on drop.
struct DevInfoSet(HDEVINFO);

impl DevInfoSet {
    fn present(class: &Guid) -> Option<Self> {
        // SAFETY: `class` points to a live GUID, and a null enumerator and window are allowed.
        let set =
            unsafe { ffi::SetupDiGetClassDevsW(class, ptr::null(), ptr::null_mut(), ffi::DIGCF_PRESENT) };
        (set != INVALID_HANDLE_VALUE && !set.is_null()).then_some(Self(set))
    }

    fn device(&self, index: u32) -> Option<SpDevinfoData> {
        let mut data =
            SpDevinfoData { cb_size: size_of::<SpDevinfoData>() as u32, ..SpDevinfoData::default() };
        // SAFETY: the device info set is valid, and `data` carries its size in cb_size.
        let ok = unsafe { ffi::SetupDiEnumDeviceInfo(self.0, index, &mut data) };
        (ok != 0).then_some(data)
    }

    fn instance_id(&self, data: &SpDevinfoData) -> Option<String> {
        let mut buf = [0u16; 512];
        let mut required = 0u32;
        // SAFETY: the set and element are valid, and `buf` is writable for `buf.len()` u16s.
        let ok = unsafe {
            ffi::SetupDiGetDeviceInstanceIdW(self.0, data, buf.as_mut_ptr(), buf.len() as u32, &mut required)
        };
        (ok != 0).then(|| from_wide(&buf))
    }

    fn string_property(&self, data: &SpDevinfoData, property: u32) -> Option<String> {
        let mut buf = [0u16; 512];
        let mut reg_type = 0u32;
        let mut required = 0u32;
        // SAFETY: the set and element are valid, and `buf` is writable for the byte size passed.
        let ok = unsafe {
            ffi::SetupDiGetDeviceRegistryPropertyW(
                self.0,
                data,
                property,
                &mut reg_type,
                buf.as_mut_ptr().cast::<u8>(),
                (buf.len() * 2) as u32,
                &mut required,
            )
        };
        if ok == 0 || reg_type != ffi::REG_SZ {
            return None;
        }
        reg_string(&buf, required)
    }

    /// The `PortName`, such as `COM3`, from the device's hardware registry key.
    fn port_name(&self, data: &SpDevinfoData) -> Option<String> {
        // SAFETY: the set and element are valid, and the device key is opened read-only.
        let key = unsafe {
            ffi::SetupDiOpenDevRegKey(self.0, data, ffi::DICS_FLAG_GLOBAL, 0, ffi::DIREG_DEV, ffi::KEY_READ)
        };
        if key == INVALID_HANDLE_VALUE || key.is_null() {
            return None;
        }
        RegKey(key).string_value("PortName")
    }
}

impl Drop for DevInfoSet {
    fn drop(&mut self) {
        // SAFETY: `self.0` came from a successful SetupDiGetClassDevsW and is
        // destroyed exactly once, here.
        unsafe {
            ffi::SetupDiDestroyDeviceInfoList(self.0);
        }
    }
}

/// An open registry key, closed on drop.
struct RegKey(HKEY);

impl RegKey {
    fn open_hklm(path: &str) -> Option<Self> {
        let path = wide(path);
        let mut key: HKEY = ptr::null_mut();
        // SAFETY: `path` is NUL-terminated and outlives the call, and `key` is a live out-pointer.
        let status =
            unsafe { ffi::RegOpenKeyExW(ffi::HKEY_LOCAL_MACHINE, path.as_ptr(), 0, ffi::KEY_READ, &mut key) };
        (status == ffi::ERROR_SUCCESS).then_some(Self(key))
    }

    fn string_value(&self, name: &str) -> Option<String> {
        let name = wide(name);
        let mut buf = [0u16; 256];
        let mut bytes = (buf.len() * 2) as u32;
        let mut value_type = 0u32;
        // SAFETY: the key is open, `name` is NUL-terminated and `buf` is writable for `bytes`
        // bytes.
        let status = unsafe {
            ffi::RegQueryValueExW(
                self.0,
                name.as_ptr(),
                ptr::null_mut(),
                &mut value_type,
                buf.as_mut_ptr().cast::<u8>(),
                &mut bytes,
            )
        };
        if status != ffi::ERROR_SUCCESS || value_type != ffi::REG_SZ {
            return None;
        }
        reg_string(&buf, bytes)
    }

    /// The data of every `REG_SZ` value. Value names are ignored.
    fn string_values(&self) -> Vec<String> {
        let mut out = Vec::new();
        for index in 0.. {
            let mut name = [0u16; 256];
            let mut name_len = name.len() as u32;
            let mut data = [0u16; 256];
            let mut data_len = (data.len() * 2) as u32;
            let mut value_type = 0u32;
            // SAFETY: the key is open and both buffers are writable for the lengths passed.
            // `name_len` counts u16 units and `data_len` counts bytes.
            let status = unsafe {
                ffi::RegEnumValueW(
                    self.0,
                    index,
                    name.as_mut_ptr(),
                    &mut name_len,
                    ptr::null_mut(),
                    &mut value_type,
                    data.as_mut_ptr().cast::<u8>(),
                    &mut data_len,
                )
            };
            match status {
                ffi::ERROR_SUCCESS => {}
                ffi::ERROR_MORE_DATA => continue, // skip an absurdly long entry
                _ => break,                       // ERROR_NO_MORE_ITEMS or failure
            }
            if value_type == ffi::REG_SZ
                && let Some(s) = reg_string(&data, data_len)
            {
                out.push(s);
            }
        }
        out
    }
}

impl Drop for RegKey {
    fn drop(&mut self) {
        // SAFETY: `self.0` is an open key owned by this value, closed exactly once.
        unsafe {
            ffi::RegCloseKey(self.0);
        }
    }
}

/// The Device Manager problem code, 0 for a working device or `None` if unknown.
fn dev_problem(dev_inst: u32) -> Option<u32> {
    let mut status = 0u32;
    let mut problem = 0u32;
    // SAFETY: both out-pointers are live, and `dev_inst` came from SetupDiEnumDeviceInfo.
    let cr = unsafe { ffi::CM_Get_DevNode_Status(&mut status, &mut problem, dev_inst, 0) };
    (cr == ffi::CR_SUCCESS).then_some(problem)
}

/// Lists the present, working COM ports of the Ports and Modem setup classes with their USB ids
/// and friendly names. Any other ports in `HKLM\HARDWARE\DEVICEMAP\SERIALCOMM` follow without
/// details.
pub(in crate::transport) fn enumerate_ports() -> Result<Vec<PortCandidate>> {
    let mut ports: Vec<PortCandidate> = Vec::new();
    for class in [GUID_DEVCLASS_PORTS, GUID_DEVCLASS_MODEM] {
        let Some(set) = DevInfoSet::present(&class) else {
            continue;
        };
        for index in 0.. {
            let Some(data) = set.device(index) else {
                break;
            };
            if dev_problem(data.dev_inst) != Some(0) {
                continue; // disabled or failed device
            }
            let Some(port_name) = set.port_name(&data) else {
                continue;
            };
            if port_name.starts_with("LPT") || ports.iter().any(|p| p.port_name == port_name) {
                continue;
            }
            let (vid, pid) = set.instance_id(&data).as_deref().and_then(parse_usb_ids).unzip();
            let description = set
                .string_property(&data, ffi::SPDRP_FRIENDLYNAME)
                .or_else(|| set.string_property(&data, ffi::SPDRP_DEVICEDESC));
            let is_rp360 = is_rp360(vid, pid, description.as_deref());
            ports.push(PortCandidate { port_name, vid, pid, description, is_rp360 });
        }
    }
    if let Some(key) = RegKey::open_hklm(r"HARDWARE\DEVICEMAP\SERIALCOMM") {
        for port_name in key.string_values() {
            if !ports.iter().any(|p| p.port_name == port_name) {
                ports.push(PortCandidate {
                    port_name,
                    vid: None,
                    pid: None,
                    description: None,
                    is_rp360: false,
                });
            }
        }
    }
    Ok(ports)
}
