//! One meter per TUN interface. Packet I/O only touches two relaxed counters.
//! The screen holds no tunnel resources and samples only when visible.
use std::sync::{
    atomic::{AtomicU64, Ordering::Relaxed},
    Arc, Mutex, Weak,
};

static ACTIVE: Mutex<Weak<Meter>> = Mutex::new(Weak::new());

#[derive(Default)]
pub struct Meter {
    received: AtomicU64,
    sent: AtomicU64,
    previous: Mutex<Sample>,
}

#[derive(Default)]
struct Sample {
    ms: u64,
    bytes: [u64; 2],
    rates: [u64; 2],
}

impl Meter {
    pub fn start() -> Arc<Self> {
        let meter = Arc::new(Self::default());
        if let Ok(mut active) = ACTIVE.lock() {
            *active = Arc::downgrade(&meter);
        }
        meter
    }

    pub fn received(&self, bytes: usize) {
        self.received.fetch_add(bytes as u64, Relaxed);
    }

    pub fn sent(&self, bytes: usize) {
        self.sent.fetch_add(bytes as u64, Relaxed);
    }

    pub fn diagnostic(&self, seconds: u64) -> String {
        format!(
            "{}s · RX {} · TX {}",
            seconds,
            quantity(self.received.load(Relaxed), false, false),
            quantity(self.sent.load(Relaxed), false, false)
        )
    }
    fn sample(&self, ms: u64, ru: bool) -> [String; 6] {
        let bytes = [self.received.load(Relaxed), self.sent.load(Relaxed)];
        let mut prev = self.previous.lock().unwrap_or_else(|e| e.into_inner());
        let dt = ms.saturating_sub(prev.ms);
        // Keep a recent rate through a rapid redraw, discard stale samples
        // after sleep or when returning from another screen.
        if dt >= 500 || ms < prev.ms {
            let rates = if (500..=3000).contains(&dt) {
                [0, 1].map(|i| bytes[i].saturating_sub(prev.bytes[i]).saturating_mul(8000) / dt)
            } else {
                [0; 2]
            };
            *prev = Sample { ms, bytes, rates };
        }
        let rates = prev.rates;
        drop(prev);
        let seconds = ms / 1000;
        let size = |value| quantity(value, false, ru);
        [
            format!(
                "{:02}:{:02}:{:02}",
                seconds / 3600,
                seconds / 60 % 60,
                seconds % 60
            ),
            quantity(rates[0], true, ru),
            quantity(rates[1], true, ru),
            size(bytes[0]),
            size(bytes[1]),
            size(bytes[0].saturating_add(bytes[1])),
        ]
    }
}

pub fn display(ms: u64, ru: bool) -> [String; 6] {
    let meter = ACTIVE.lock().ok().and_then(|weak| weak.upgrade());
    meter.as_deref().unwrap_or(&Meter::default()).sample(ms, ru)
}

fn quantity(value: u64, rate: bool, ru: bool) -> String {
    let units = match (rate, ru) {
        (true, true) => ["бит/с", "Кбит/с", "Мбит/с", "Гбит/с", "Тбит/с"],
        (true, false) => ["bit/s", "kbit/s", "Mbit/s", "Gbit/s", "Tbit/s"],
        (false, true) => ["Б", "КБ", "МБ", "ГБ", "ТБ"],
        (false, false) => ["B", "kB", "MB", "GB", "TB"],
    };
    let mut scale = 1;
    let mut unit = units[0];
    for next in &units[1..] {
        if value / scale < 1000 {
            break;
        }
        unit = next;
        scale *= 1000;
    }
    let whole = value / scale;
    let fraction = value % scale * 10 / scale;
    if fraction == 0 {
        format!("{whole} {unit}")
    } else {
        let point = if ru { ',' } else { '.' };
        format!("{whole}{point}{fraction} {unit}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disconnect_report_contains_only_uptime_and_counters() {
        let m = Meter::default();
        m.received(1299);
        m.sent(100);
        assert_eq!(m.diagnostic(123), "123s · RX 1.2 kB · TX 100 B");
    }
    #[test]
    fn separates_directions_and_measures_actual_intervals() {
        let meter = Meter::default();
        meter.received(1_500_000);
        meter.sent(125_000);
        assert_eq!(
            meter.sample(2000, true),
            [
                "00:00:02",
                "6 Мбит/с",
                "500 Кбит/с",
                "1,5 МБ",
                "125 КБ",
                "1,6 МБ"
            ]
        );
        assert_eq!(meter.sample(2020, false)[1], "6 Mbit/s");
        meter.sent(750);
        assert_eq!(meter.sample(3200, false)[1..3], ["0 bit/s", "5 kbit/s"]);
        assert_eq!(meter.sample(4200, false)[2], "0 bit/s");
    }

    #[test]
    fn idle_screen_does_not_lose_bytes_or_report_stale_rates() {
        let meter = Meter::default();
        meter.received(5_000_000_000);
        meter.sent(500_000_000);
        assert_eq!(
            meter.sample(90_061_700, false),
            ["25:01:01", "0 bit/s", "0 bit/s", "5 GB", "500 MB", "5.5 GB"]
        );
        let fresh = Meter::default();
        assert_eq!(fresh.sample(0, true)[5], "0 Б");
    }
}
