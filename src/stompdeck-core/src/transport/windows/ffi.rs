// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — Win32 declarations
// Copyright (C) 2026 Micca Dev
//
// Hand-written declarations of the few Win32 types, constants and functions that the serial
// port and port discovery use.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

// Win32 type names kept as in the SDK headers.
#![allow(clippy::upper_case_acronyms)]

use std::ffi::c_void;
use std::ptr;

pub type HANDLE = *mut c_void;
pub type HKEY = *mut c_void;
pub type HDEVINFO = *mut c_void;
pub type BOOL = i32;

pub const INVALID_HANDLE_VALUE: HANDLE = ptr::without_provenance_mut(usize::MAX);
/// `(HKEY)(ULONG_PTR)(LONG)0x80000002`, sign-extended on 64-bit.
pub const HKEY_LOCAL_MACHINE: HKEY = ptr::without_provenance_mut(0x8000_0002_u32 as i32 as isize as usize);

pub const GENERIC_READ: u32 = 0x8000_0000;
pub const GENERIC_WRITE: u32 = 0x4000_0000;
pub const OPEN_EXISTING: u32 = 3;
pub const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;

pub const FORMAT_MESSAGE_IGNORE_INSERTS: u32 = 0x0200;
pub const FORMAT_MESSAGE_FROM_SYSTEM: u32 = 0x1000;

pub const NOPARITY: u8 = 0;
pub const ONESTOPBIT: u8 = 0;

pub const DIGCF_PRESENT: u32 = 0x2;
pub const SPDRP_DEVICEDESC: u32 = 0x00;
pub const SPDRP_FRIENDLYNAME: u32 = 0x0C;
pub const DICS_FLAG_GLOBAL: u32 = 0x1;
pub const DIREG_DEV: u32 = 0x1;
pub const CR_SUCCESS: u32 = 0;

pub const KEY_READ: u32 = 0x2_0019;
pub const REG_SZ: u32 = 1;
pub const ERROR_SUCCESS: i32 = 0;
pub const ERROR_MORE_DATA: i32 = 234;

/// `DCB` from winbase.h. The bit fields from `fBinary` to `fDummy2` are packed into `flags`,
/// lowest bit first.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dcb {
    pub dcb_length: u32,
    pub baud_rate: u32,
    pub flags: u32,
    pub w_reserved: u16,
    pub xon_lim: u16,
    pub xoff_lim: u16,
    pub byte_size: u8,
    pub parity: u8,
    pub stop_bits: u8,
    pub xon_char: i8,
    pub xoff_char: i8,
    pub error_char: i8,
    pub eof_char: i8,
    pub evt_char: i8,
    pub w_reserved1: u16,
}

/// Bit positions inside [`Dcb::flags`].
pub mod dcb_flags {
    pub const F_BINARY: u32 = 1 << 0;
    pub const F_PARITY: u32 = 1 << 1;
    pub const F_OUTX_CTS_FLOW: u32 = 1 << 2;
    pub const F_OUTX_DSR_FLOW: u32 = 1 << 3;
    /// The two `fDtrControl` bits. 0 means `DTR_CONTROL_DISABLE`.
    pub const DTR_CONTROL_MASK: u32 = 0b11 << 4;
    pub const F_DSR_SENSITIVITY: u32 = 1 << 6;
    // Bit 7 is fTXContinueOnXoff, which keeps the driver's value.
    pub const F_OUT_X: u32 = 1 << 8;
    pub const F_IN_X: u32 = 1 << 9;
    pub const F_ERROR_CHAR: u32 = 1 << 10;
    pub const F_NULL: u32 = 1 << 11;
    /// The two `fRtsControl` bits. 0 means `RTS_CONTROL_DISABLE`.
    pub const RTS_CONTROL_MASK: u32 = 0b11 << 12;
    pub const F_ABORT_ON_ERROR: u32 = 1 << 14;
}

/// `COMMTIMEOUTS` from winbase.h, with all values in milliseconds.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommTimeouts {
    pub read_interval_timeout: u32,
    pub read_total_timeout_multiplier: u32,
    pub read_total_timeout_constant: u32,
    pub write_total_timeout_multiplier: u32,
    pub write_total_timeout_constant: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Guid {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

/// `SP_DEVINFO_DATA` from setupapi.h.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SpDevinfoData {
    pub cb_size: u32,
    pub class_guid: Guid,
    pub dev_inst: u32,
    pub reserved: usize,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn CreateFileW(
        file_name: *const u16,
        desired_access: u32,
        share_mode: u32,
        security_attributes: *mut c_void,
        creation_disposition: u32,
        flags_and_attributes: u32,
        template_file: HANDLE,
    ) -> HANDLE;
    pub fn CloseHandle(handle: HANDLE) -> BOOL;
    pub fn ReadFile(
        file: HANDLE,
        buffer: *mut u8,
        bytes_to_read: u32,
        bytes_read: *mut u32,
        overlapped: *mut c_void,
    ) -> BOOL;
    pub fn WriteFile(
        file: HANDLE,
        buffer: *const u8,
        bytes_to_write: u32,
        bytes_written: *mut u32,
        overlapped: *mut c_void,
    ) -> BOOL;
    pub fn GetCommState(file: HANDLE, dcb: *mut Dcb) -> BOOL;
    pub fn SetCommState(file: HANDLE, dcb: *const Dcb) -> BOOL;
    pub fn SetCommTimeouts(file: HANDLE, timeouts: *const CommTimeouts) -> BOOL;
    pub fn FormatMessageW(
        flags: u32,
        source: *const c_void,
        message_id: u32,
        language_id: u32,
        buffer: *mut u16,
        size: u32,
        arguments: *const c_void,
    ) -> u32;
}

#[link(name = "setupapi")]
unsafe extern "system" {
    pub fn SetupDiGetClassDevsW(
        class_guid: *const Guid,
        enumerator: *const u16,
        hwnd_parent: *mut c_void,
        flags: u32,
    ) -> HDEVINFO;
    pub fn SetupDiEnumDeviceInfo(set: HDEVINFO, member_index: u32, data: *mut SpDevinfoData) -> BOOL;
    pub fn SetupDiDestroyDeviceInfoList(set: HDEVINFO) -> BOOL;
    pub fn SetupDiGetDeviceInstanceIdW(
        set: HDEVINFO,
        data: *const SpDevinfoData,
        instance_id: *mut u16,
        instance_id_size: u32,
        required_size: *mut u32,
    ) -> BOOL;
    pub fn SetupDiGetDeviceRegistryPropertyW(
        set: HDEVINFO,
        data: *const SpDevinfoData,
        property: u32,
        property_reg_type: *mut u32,
        buffer: *mut u8,
        buffer_size: u32,
        required_size: *mut u32,
    ) -> BOOL;
    pub fn SetupDiOpenDevRegKey(
        set: HDEVINFO,
        data: *const SpDevinfoData,
        scope: u32,
        hw_profile: u32,
        key_type: u32,
        sam_desired: u32,
    ) -> HKEY;
}

#[link(name = "cfgmgr32")]
unsafe extern "system" {
    pub fn CM_Get_DevNode_Status(
        status: *mut u32,
        problem_number: *mut u32,
        dev_inst: u32,
        flags: u32,
    ) -> u32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    pub fn RegOpenKeyExW(
        key: HKEY,
        sub_key: *const u16,
        options: u32,
        sam_desired: u32,
        result: *mut HKEY,
    ) -> i32;
    pub fn RegQueryValueExW(
        key: HKEY,
        value_name: *const u16,
        reserved: *mut u32,
        value_type: *mut u32,
        data: *mut u8,
        data_len: *mut u32,
    ) -> i32;
    pub fn RegEnumValueW(
        key: HKEY,
        index: u32,
        value_name: *mut u16,
        value_name_len: *mut u32,
        reserved: *mut u32,
        value_type: *mut u32,
        data: *mut u8,
        data_len: *mut u32,
    ) -> i32;
    pub fn RegCloseKey(key: HKEY) -> i32;
}
