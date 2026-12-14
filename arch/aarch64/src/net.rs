// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Постоянное TCP-соединение и DNS для TLS/HTTP (API ядра i386).

pub fn ready() -> bool {
    crate::virtio_net_init()
}

pub fn parse_ipv4(text: &[u8]) -> Option<[u8; 4]> {
    crate::parse_ipv4(text)
}

pub fn poll() {
    tcp::pump();
}

pub mod dns {
    pub fn resolve(host: &[u8]) -> Option<[u8; 4]> {
        crate::net_resolve(host)
    }
}

pub mod tcp {
    static mut PORT: u16 = 0;
    static mut DEST_PORT: u16 = 0;
    static mut PEER: [u8; 4] = [0; 4];
    static mut SEQUENCE: u32 = 0;
    static mut ACKNOWLEDGMENT: u32 = 0;
    static mut PEER_ACK: u32 = 0;
    static mut RX: [u8; 65536] = [0; 65536];
    static mut RX_LEN: usize = 0;
    static mut CONNECTED: bool = false;
    static mut CLOSED: bool = false;

    fn send_raw(flags: u8, payload: &[u8]) {
        unsafe {
            crate::net_send_tcp(
                PEER,
                PORT,
                DEST_PORT,
                SEQUENCE,
                ACKNOWLEDGMENT,
                flags,
                payload,
            );
        }
    }

    pub fn pump() {
        if unsafe { PORT } == 0 {
            return;
        }

        let port = unsafe { PORT };

        while let Some(segment) = crate::net_receive_tcp(port) {
            unsafe {
                PEER_ACK = segment.acknowledgment;
            }

            if segment.length > 0 {
                if segment.sequence == unsafe { ACKNOWLEDGMENT } {
                    let room = 65536usize - unsafe { RX_LEN };
                    let take = segment.length.min(room);

                    if take > 0 {
                        unsafe {
                            RX[RX_LEN..RX_LEN + take].copy_from_slice(&segment.payload[..take]);
                            RX_LEN += take;
                            ACKNOWLEDGMENT = ACKNOWLEDGMENT.wrapping_add(take as u32);
                        }
                    }

                    // Подтверждаем только реально принятые байты; если
                    // места не хватило, окно временно закрыто.
                    send_raw(0x10, &[]);
                } else {
                    // Дубликат или разрыв: повторяем текущий ACK, чтобы
                    // отправитель переслал потерянный сегмент.
                    send_raw(0x10, &[]);
                }
            }

            if segment.flags & 0x01 != 0 {
                unsafe {
                    ACKNOWLEDGMENT = segment
                        .sequence
                        .wrapping_add(segment.length as u32)
                        .wrapping_add(1);
                    CLOSED = true;
                }
                send_raw(0x10, &[]);
            }
        }
    }

    pub fn connect(destination: [u8; 4], port: u16) -> bool {
        crate::virtio_net_init();

        static mut NEXT_PORT: u16 = 46010;

        unsafe {
            NEXT_PORT = NEXT_PORT.wrapping_add(1);

            if NEXT_PORT < 46010 {
                NEXT_PORT = 46010;
            }

            PEER = destination;
            PORT = NEXT_PORT;
            DEST_PORT = port;
            SEQUENCE = 1000;
            ACKNOWLEDGMENT = 0;
            PEER_ACK = 0;
            RX_LEN = 0;
            CONNECTED = false;
            CLOSED = false;
        }

        send_raw(0x02, &[]);

        let deadline = crate::timer::deadline(5);

        loop {
            while let Some(segment) = crate::net_receive_tcp(unsafe { PORT }) {
                if segment.flags & 0x12 == 0x12
                    && segment.acknowledgment == unsafe { SEQUENCE }.wrapping_add(1)
                {
                    unsafe {
                        ACKNOWLEDGMENT = segment.sequence.wrapping_add(1);
                        SEQUENCE = SEQUENCE.wrapping_add(1);
                        CONNECTED = true;
                    }
                    send_raw(0x10, &[]);
                    return true;
                }

                if segment.flags & 0x04 != 0 {
                    return false;
                }
            }

            if crate::timer::expired(deadline) {
                return false;
            }
        }
    }

    pub fn send(data: &[u8]) -> bool {
        if !unsafe { CONNECTED } {
            return false;
        }

        let mut offset = 0usize;

        while offset < data.len() {
            let take = (data.len() - offset).min(1200);
            let chunk = &data[offset..offset + take];

            send_raw(0x18, chunk);

            unsafe {
                SEQUENCE = SEQUENCE.wrapping_add(take as u32);
            }

            offset += take;

            let deadline = crate::timer::deadline(5);

            loop {
                pump();

                if unsafe { PEER_ACK } >= unsafe { SEQUENCE } {
                    break;
                }

                if crate::timer::expired(deadline) {
                    return false;
                }
            }
        }

        true
    }

    pub fn read(out: &mut [u8]) -> usize {
        pump();

        unsafe {
            let length = RX_LEN.min(out.len());
            out[..length].copy_from_slice(&RX[..length]);

            if length < RX_LEN {
                let pointer = core::ptr::addr_of_mut!(RX) as *mut u8;
                core::ptr::copy(pointer.add(length), pointer, RX_LEN - length);
            }

            RX_LEN -= length;
            length
        }
    }

    pub fn peer_closed() -> bool {
        unsafe { CLOSED }
    }

    pub fn close() {
        if unsafe { CONNECTED } {
            send_raw(0x11, &[]);
            unsafe {
                CONNECTED = false;
                PORT = 0;
            }
        }
    }
}
