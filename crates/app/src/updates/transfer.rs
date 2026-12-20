//! Bounded streaming of the signed archive; independent of the UI and transport.
use std::io;

/// Only successfully written bytes count, and never write past the signed size.
pub(super) fn copy_archive(
    input: &mut impl io::Read,
    output: &mut impl io::Write,
    total: u64,
    mut progress: impl FnMut(u64),
) -> io::Result<()> {
    let mut buffer = [0; 32 * 1024];
    let mut written = 0u64;
    loop {
        let n = match input.read(&mut buffer) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        if n == 0 {
            break;
        }
        let next = written + n as u64;
        if next > total {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "update exceeded signed size",
            ));
        }
        output.write_all(&buffer[..n])?;
        written = next;
        progress(written);
    }
    if written != total {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "incomplete update download",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn progress_only_counts_written_bytes_and_rejects_truncated_or_oversized_archives() {
        let data = vec![3; 96_240];
        let mut output = Vec::new();
        let mut counts = Vec::new();
        copy_archive(&mut data.as_slice(), &mut output, data.len() as u64, |n| {
            counts.push(n)
        })
        .unwrap();
        assert_eq!(output, data);
        assert!(counts.len() > 1 && counts.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(counts.last(), Some(&(data.len() as u64)));
        for total in [1, 200_000] {
            let mut saved = Vec::new();
            assert!(copy_archive(&mut data.as_slice(), &mut saved, total, |_| {}).is_err());
            assert!(saved.len() as u64 <= total);
        }
    }

    #[test]
    fn a_failed_write_is_not_reported_as_progress() {
        struct Broken;
        impl io::Write for Broken {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::Error::other("disk error"))
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let mut counts = Vec::new();
        assert!(copy_archive(&mut [1u8].as_slice(), &mut Broken, 1, |n| counts.push(n)).is_err());
        assert!(counts.is_empty());
    }
}
