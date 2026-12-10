//! Драйверы, переиспользуемые из 32-битного ядра.

pub mod sata;

#[path = "../../../../kernel/src/drivers/net/mod.rs"]
pub mod net;

#[path = "../../../../kernel/src/drivers/audio/mod.rs"]
pub mod audio;

#[path = "../../../../kernel/src/drivers/usb/mod.rs"]
pub mod usb;
