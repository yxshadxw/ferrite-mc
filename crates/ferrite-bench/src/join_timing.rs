use std::{
    io,
    path::Path,
    sync::{Arc, Mutex},
    time::Instant,
};

pub(super) struct JoinCapture {
    pub(super) timing: JoinTiming,
    rows: Arc<Mutex<Vec<JoinTiming>>>,
}

impl JoinCapture {
    pub(super) fn new(bot: usize, started: Instant, rows: Arc<Mutex<Vec<JoinTiming>>>) -> Self {
        Self {
            timing: JoinTiming::new(bot, started),
            rows,
        }
    }

    pub(super) fn finish(self) {
        self.rows.lock().unwrap().push(self.timing);
    }
}

pub(super) struct JoinTiming {
    bot: usize,
    started: Instant,
    pub(super) connected: Option<Instant>,
    pub(super) login_success: Option<Instant>,
    pub(super) config_finish: Option<Instant>,
    pub(super) config_ack: Option<Instant>,
    pub(super) play_login: Option<Instant>,
    pub(super) position: Option<Instant>,
    pub(super) first_chunk: Option<Instant>,
}

impl JoinTiming {
    pub(super) fn new(bot: usize, started: Instant) -> Self {
        Self {
            bot,
            started,
            connected: None,
            login_success: None,
            config_finish: None,
            config_ack: None,
            play_login: None,
            position: None,
            first_chunk: None,
        }
    }

    fn elapsed_us(&self, end: Option<Instant>) -> String {
        end.map(|end| {
            end.saturating_duration_since(self.started)
                .as_micros()
                .to_string()
        })
        .unwrap_or_default()
    }
}

pub(super) fn write_csv(path: &Path, mut rows: Vec<JoinTiming>) -> io::Result<()> {
    use std::io::Write;

    rows.sort_unstable_by_key(|row| row.bot);
    let mut file = io::BufWriter::new(std::fs::File::create(path)?);
    writeln!(
        file,
        "bot,connect_us,login_success_us,config_finish_us,config_ack_us,play_login_us,position_us,first_chunk_us"
    )?;
    for row in rows {
        writeln!(
            file,
            "{},{},{},{},{},{},{},{}",
            row.bot,
            row.elapsed_us(row.connected),
            row.elapsed_us(row.login_success),
            row.elapsed_us(row.config_finish),
            row.elapsed_us(row.config_ack),
            row.elapsed_us(row.play_login),
            row.elapsed_us(row.position),
            row.elapsed_us(row.first_chunk),
        )?;
    }
    file.flush()
}
