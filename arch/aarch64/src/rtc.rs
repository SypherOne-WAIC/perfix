//! RTC-совместимость для TLS (проверка сертификатов).

pub fn second() -> u64 {
    crate::rtc_seconds().unwrap_or(0)
}

pub fn utc_now() -> Option<(u32, u32, u32, u32, u32)> {
    let seconds = crate::rtc_seconds()?;
    let (year, month, day, hour, minute, _) = crate::timestamp_parts(seconds);

    Some((year as u32, month as u32, day as u32, hour as u32, minute as u32))
}
