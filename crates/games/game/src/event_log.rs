use {
    chrono::{DateTime, Local},
    std::{collections::HashMap, fs::OpenOptions, io::Write},
    thiserror::Error,
    veyveytool_memory::{
        appdata::{AppDataError, app_data_dir},
        slice_ops::read_from_slice,
        sys::sys_error::SysResult,
    },
};

#[derive(Clone, Copy)]
pub struct EventRecord {
    pub event_id: u32,
    pub state: bool,
    pub time_stamp: DateTime<Local>,
}

impl EventRecord {
    fn read_at(bytes: &[u8], offset: u64, time_stamp: DateTime<Local>) -> SysResult<Self> {
        Ok(Self {
            event_id: read_from_slice::<u32>(bytes, offset)?,
            state: read_from_slice::<u8>(bytes, offset + 4)? != 0x0,
            time_stamp,
        })
    }
}

#[derive(Default)]
pub struct EventLog {
    pub records: Vec<EventRecord>,
    excluded: Vec<u32>,
    push_duplicates: bool,
    dupe_map: HashMap<u32, bool>,
    read_idx: i32,
}

impl EventLog {
    pub fn poll(&mut self, write_idx: i32, buffer: &[u8]) -> SysResult {
        self.read_records(
            write_idx,
            (write_idx.wrapping_sub(self.read_idx)) & 511,
            buffer,
        )
    }

    /// Reads a monotonic wrapping writer count, retaining the newest ring after an overrun.
    pub fn poll_count(&mut self, write_count: u32, buffer: &[u8]) -> SysResult {
        let count = write_count.wrapping_sub(self.read_idx as u32).min(512);
        self.read_idx = write_count.wrapping_sub(count) as i32;
        self.read_records(write_count as i32, count as i32, buffer)
    }

    fn read_records(&mut self, write_idx: i32, num_to_read: i32, buffer: &[u8]) -> SysResult {
        let now = Local::now();
        for i in 0..num_to_read {
            let idx = self.read_idx.wrapping_add(i) & 511;
            let read_offset = idx * 5;

            let record = EventRecord::read_at(buffer, read_offset as u64, now)?;

            if (self.push_duplicates || self.dupe_map.get(&record.event_id) != Some(&record.state))
                && !self.excluded.contains(&record.event_id)
                && self.records.len() < 5000
            {
                self.records.push(record);
            }
            self.dupe_map.insert(record.event_id, record.state);
        }
        self.read_idx = write_idx;
        Ok(())
    }

    /// Clears visible records while retaining filters and the current writer position.
    pub fn clear_at(&mut self, write_idx: i32) {
        self.records.clear();
        self.dupe_map.clear();
        self.read_idx = write_idx;
    }

    pub fn exclude(&mut self, event_id: u32) {
        if !self.excluded.contains(&event_id) {
            self.excluded.push(event_id);
            self.records.retain(|record| record.event_id != event_id);
        }
    }

    pub fn export(&self, file_prefix: &'static str) -> Result<String, ExportError> {
        if self.records.is_empty() {
            return Err(ExportError::Empty);
        }

        let appdata_dir = app_data_dir()?;
        let time = Local::now().format("%Y%m%d_%H%M%S%.3f");
        let dir = appdata_dir.join("event_logs");

        std::fs::create_dir_all(&dir)?;

        let log_path = dir.join(format!("{file_prefix}_event_{time}.log"));

        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&log_path)?;

        for record in &self.records {
            let time_stamp = record.time_stamp.format("%H:%M:%S");
            writeln!(
                file,
                "{} {:<10} {}",
                time_stamp,
                record.event_id,
                record.state.to_string().to_uppercase(),
            )?;
        }
        Ok(log_path.display().to_string())
    }
}

pub trait EventLogger {
    fn event_log(&self) -> &EventLog;
    fn event_log_mut(&mut self) -> &mut EventLog;
    fn file_prefix(&self) -> &'static str;
    fn read_buffer(&self) -> SysResult<[u8; 0x1000]>;
    fn write_idx(&self) -> SysResult<i32>;
    fn clear_cave(&self) -> SysResult;
    fn toggle_hook(&self) -> anyhow::Result<()>;
    /// Whether the hook in the game is the one that fills this buffer, and
    /// not another tool's.
    fn is_ours(&self) -> SysResult<bool>;

    /// Reads new records. The writer index comes first, so the 4 KiB ring is
    /// only read when something was written, and always holds every record
    /// up to that index.
    fn poll(&mut self) -> SysResult {
        let write_idx = self.write_idx()?;
        if write_idx == self.event_log().read_idx {
            return Ok(());
        }
        let bytes = self.read_buffer()?;
        self.event_log_mut().poll(write_idx, &bytes)
    }

    fn clear(&mut self) -> SysResult {
        let log = self.event_log_mut();
        log.records.clear();
        log.dupe_map.clear();
        log.read_idx = 0;
        self.clear_cave()
    }

    fn export(&self) -> Result<String, ExportError> {
        self.event_log().export(self.file_prefix())
    }

    fn entries(&self) -> &Vec<EventRecord> {
        &self.event_log().records
    }

    fn exclude(&mut self, event_id: u32) {
        self.event_log_mut().exclude(event_id)
    }

    fn get_excluded(&self) -> &Vec<u32> {
        &self.event_log().excluded
    }

    fn is_show_duplicates(&self) -> bool {
        self.event_log().push_duplicates
    }
    fn toggle_show_duplicates(&mut self) {
        let log = self.event_log_mut();
        log.push_duplicates = !log.push_duplicates
    }
}

#[derive(Debug, Error)]
pub enum ExportError {
    #[error("Log is empty")]
    Empty,
    #[error("{err}")]
    AppData { err: AppDataError },
}

impl From<AppDataError> for ExportError {
    fn from(err: AppDataError) -> Self {
        Self::AppData { err }
    }
}

impl From<std::io::Error> for ExportError {
    fn from(err: std::io::Error) -> Self {
        Self::AppData {
            err: AppDataError::Io(err.kind()),
        }
    }
}

#[macro_export]
macro_rules! impl_event_logger {
    ($struct:ident, $file_prefix:literal, $write_idx:path, $buffer:path, $site:path, $code:path) => {
        #[derive(Default)]
        pub struct $struct {
            event_log: $crate::event_log::EventLog,
        }

        impl $crate::event_log::EventLogger for $struct {
            fn event_log(&self) -> &$crate::event_log::EventLog {
                &self.event_log
            }
            fn event_log_mut(&mut self) -> &mut $crate::event_log::EventLog {
                &mut self.event_log
            }
            fn file_prefix(&self) -> &'static str {
                $file_prefix
            }
            fn write_idx(&self) -> SysResult<i32> {
                read::<i32>($write_idx)
            }
            fn read_buffer(&self) -> SysResult<[u8; 0x1000]> {
                read::<[u8; 0x1000]>($buffer)
            }
            fn clear_cave(&self) -> SysResult {
                write::<i32>($write_idx, 0x0)?;
                write_bytes($buffer, &[0x0; 0x1000])
            }
            fn toggle_hook(&self) -> anyhow::Result<()> {
                StartEventLogger.toggle()
            }
            fn is_ours(&self) -> SysResult<bool> {
                veyveytool_memory::sys::jumps_to($site, $code)
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use super::EventLog;

    #[test]
    fn clear_at_preserves_filters_and_resumes_at_writer() {
        let mut log = EventLog::default();
        log.exclude(42);
        log.push_duplicates = true;
        let mut bytes = [0u8; 0x1000];
        bytes[..4].copy_from_slice(&7u32.to_le_bytes());
        bytes[4] = 1;
        log.poll(1, &bytes).unwrap();
        log.clear_at(1);
        log.poll(1, &bytes).unwrap();
        assert!(log.records.is_empty());
        assert_eq!(log.excluded, [42]);
        assert!(log.push_duplicates);
        bytes[5..9].copy_from_slice(&7u32.to_le_bytes());
        bytes[9] = 1;
        log.poll(2, &bytes).unwrap();
        assert_eq!(log.records.len(), 1);
        assert_eq!(log.records[0].event_id, 7);
    }

    #[test]
    fn monotonic_ring_handles_full_laps_overruns_and_counter_wrap() {
        let mut log = EventLog {
            push_duplicates: true,
            ..EventLog::default()
        };
        let mut bytes = [0u8; 0x1000];
        for index in 0..512usize {
            bytes[index * 5..index * 5 + 4].copy_from_slice(&(index as u32).to_le_bytes());
        }
        log.poll_count(512, &bytes).unwrap();
        assert_eq!(log.records.len(), 512);
        log.clear_at(0);
        log.poll_count(1025, &bytes).unwrap();
        assert_eq!(log.records.len(), 512);
        assert_eq!(log.records[0].event_id, 1);
        assert_eq!(log.records[511].event_id, 0);
        log.clear_at(-1);
        log.poll_count(1, &bytes).unwrap();
        assert_eq!(log.records.len(), 2);
        assert_eq!(log.records[0].event_id, 511);
        assert_eq!(log.records[1].event_id, 0);
    }
}
