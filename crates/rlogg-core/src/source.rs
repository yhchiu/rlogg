//! Positioned reads from a log file that another program may be writing.

use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Identifies a file independently of its path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileId(u64, u64);

/// A log file that is opened on demand.
///
/// On Windows a file that is deleted while someone has it open keeps its name
/// until the last handle is closed, so log rotation fails. There, every
/// operation opens the file for itself and closes it afterwards. Elsewhere one
/// handle is kept, which also keeps a deleted file readable.
pub struct FileSource {
    path: PathBuf,
    held: Mutex<Option<Arc<File>>>,
}

const HOLD_OPEN: bool = cfg!(not(windows));

impl FileSource {
    pub fn new(path: PathBuf) -> Self {
        FileSource {
            path,
            held: Mutex::new(None),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn open(&self) -> io::Result<Arc<File>> {
        if !HOLD_OPEN {
            return open_shared(&self.path).map(Arc::new);
        }
        let mut held = self.held.lock().unwrap();
        if let Some(file) = &*held {
            return Ok(file.clone());
        }
        let file = Arc::new(open_shared(&self.path)?);
        *held = Some(file.clone());
        Ok(file)
    }

    /// Opens whatever file is at the path now, and uses it from here on.
    pub fn reopen(&self) -> io::Result<Arc<File>> {
        let file = Arc::new(open_shared(&self.path)?);
        if HOLD_OPEN {
            *self.held.lock().unwrap() = Some(file.clone());
        }
        Ok(file)
    }
}

/// Opens a file for reading without stopping others from writing, renaming or
/// deleting it. This is the default sharing mode of the standard library.
fn open_shared(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Tells the cache manager to drop pages behind us, so that reading a
        // huge file does not push everything else out of memory.
        const FILE_FLAG_SEQUENTIAL_SCAN: u32 = 0x0800_0000;
        options.custom_flags(FILE_FLAG_SEQUENTIAL_SCAN);
    }
    options.open(path)
}

/// Identifies the file at `path`, together with its metadata.
pub fn identify(path: &Path) -> io::Result<(FileId, Metadata)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = std::fs::metadata(path)?;
        Ok((FileId(meta.dev(), meta.ino()), meta))
    }
    #[cfg(windows)]
    {
        // Metadata from an open handle is current. Directory listings may show
        // an old size while another program has the file open.
        let file = open_shared(path)?;
        let info = winapi_util::file::information(&file)?;
        let id = FileId(info.volume_serial_number(), info.file_index());
        Ok((id, file.metadata()?))
    }
}

/// Reads until `buf` is full or the file ends. Returns the number of bytes read.
pub fn read_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<usize> {
    let mut done = 0;
    while done < buf.len() {
        #[cfg(unix)]
        let result =
            std::os::unix::fs::FileExt::read_at(file, &mut buf[done..], offset + done as u64);
        #[cfg(windows)]
        let result =
            std::os::windows::fs::FileExt::seek_read(file, &mut buf[done..], offset + done as u64);
        match result {
            Ok(0) => break,
            Ok(n) => done += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(done)
}
