//! Ersatz für ein Betriebssystem in den Tests (tests/boot/run.py): meldet auf der seriellen
//! Schnittstelle, unter welchem Pfad es gestartet wurde, und schaltet aus.
#![cfg_attr(target_os = "uefi", no_main, no_std)]

#[cfg(not(target_os = "uefi"))]
fn main() {
    eprintln!("nur als UEFI-Programm sinnvoll (--target x86_64-unknown-uefi)");
}

#[cfg(target_os = "uefi")]
mod efi {
    extern crate alloc;
    use alloc::{format, string::ToString};
    use uefi::prelude::*;
    use uefi::proto::console::serial::Serial;
    use uefi::proto::device_path::text::{AllowShortcuts, DisplayOnly};
    use uefi::proto::loaded_image::LoadedImage;

    #[entry]
    fn main() -> Status {
        let path = boot::open_protocol_exclusive::<LoadedImage>(boot::image_handle())
            .ok()
            .and_then(|l| l.file_path()?.to_string16(DisplayOnly(true), AllowShortcuts(true)).ok().map(|s| s.to_string()))
            .unwrap_or_default();
        if let Ok(h) = boot::get_handle_for_protocol::<Serial>() {
            if let Ok(mut s) = boot::open_protocol_exclusive::<Serial>(h) {
                let _ = s.write_exact(format!("\r\nERSATZ-SYSTEM {path}\r\n").as_bytes());
            }
        }
        uefi::runtime::reset(uefi::runtime::ResetType::SHUTDOWN, Status::SUCCESS, None);
        Status::SUCCESS
    }

    #[panic_handler]
    fn panic(_: &core::panic::PanicInfo) -> ! {
        loop {}
    }
}
