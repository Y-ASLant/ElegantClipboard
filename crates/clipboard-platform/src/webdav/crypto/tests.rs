use super::*;
use std::sync::atomic::Ordering;

const PASSPHRASE: &str = "test only vault passphrase";
const PURPOSE: &str = "media/图.png";
static ACTIVE: AtomicBool = AtomicBool::new(false);

fn sealed(vault: &Vault, data: &[u8]) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let written = vault.seal(PURPOSE, data, data.len() as u64, &mut bytes, &ACTIVE)?;
    assert_eq!(written, bytes.len() as u64);
    Ok(bytes)
}

fn rejected(vault: &Vault, purpose: &str, ciphertext: &[u8]) -> Vec<u8> {
    let mut staged = Vec::new();
    assert!(
        vault
            .open(purpose, ciphertext, u64::MAX, &mut staged, &ACTIVE)
            .is_err()
    );
    staged
}

#[test]
fn marker_authenticates_the_passphrase_version_and_salt() -> Result<()> {
    let (vault, mut marker) = Vault::create(PASSPHRASE)?;
    let reopened = Vault::unlock(PASSPHRASE, &marker)?;
    let name = vault.object_name(PURPOSE);
    assert_eq!(name, reopened.object_name(PURPOSE));
    assert!(super::super::media::valid_hash(&name));
    assert_ne!(name, reopened.object_name("media/图.PNG"));
    assert!(Vault::unlock("other passphrase", &marker).is_err());
    for byte in [7, PREFIX - 1, PREFIX] {
        marker[byte] ^= 1;
        assert!(Vault::unlock(PASSPHRASE, &marker).is_err());
        marker[byte] ^= 1;
    }
    assert!(Vault::unlock(PASSPHRASE, &marker[..marker.len() - 1]).is_err());
    marker.push(0);
    assert!(Vault::unlock(PASSPHRASE, &marker).is_err());
    Ok(())
}

#[test]
fn exact_chunks_and_empty_streams_require_an_authenticated_end() -> Result<()> {
    let (vault, marker) = Vault::create(PASSPHRASE)?;
    let reopened = Vault::unlock(PASSPHRASE, &marker)?;
    for size in [0, 1, CHUNK - 1, CHUNK, CHUNK + 1, 2 * CHUNK] {
        let data: Vec<_> = (0..size).map(|i| i as u8).collect();
        let mut bytes = sealed(&vault, &data)?;
        let mut restored = Vec::new();
        let written = reopened.open(
            PURPOSE,
            bytes.as_slice(),
            size as u64,
            &mut restored,
            &ACTIVE,
        )?;
        assert_eq!(written, size as u64);
        assert_eq!(restored, data);
        rejected(&reopened, PURPOSE, &bytes[..bytes.len() - 1]);
        bytes.push(0);
        rejected(&reopened, PURPOSE, &bytes);
    }
    Ok(())
}

#[test]
fn rejects_substitution_and_tampering_before_emitting_the_affected_chunk() -> Result<()> {
    let (vault, _) = Vault::create(PASSPHRASE)?;
    let (other, _) = Vault::create(PASSPHRASE)?;
    assert_ne!(vault.object_name(PURPOSE), other.object_name(PURPOSE));
    let data = vec![42; CHUNK * 2 + 3];
    let mut bytes = sealed(&vault, &data)?;
    let second = sealed(&vault, &data)?;
    assert_ne!(bytes[16..HEADER], second[16..HEADER]);
    assert!(rejected(&other, PURPOSE, &bytes).is_empty());
    assert!(rejected(&vault, "media/图.PNG", &bytes).is_empty());

    // Altering the length by one still leaves the first chunk full: only
    // authentication of the complete header can catch that change here.
    for byte in [7, 15, 16, HEADER, HEADER + CHUNK] {
        bytes[byte] ^= 1;
        assert!(rejected(&vault, PURPOSE, &bytes).is_empty());
        bytes[byte] ^= 1;
    }
    let boundary = HEADER + CHUNK + TAG;
    assert_eq!(rejected(&vault, PURPOSE, &bytes[..boundary]), data[..CHUNK]);
    bytes[..HEADER].copy_from_slice(&second[..HEADER]);
    assert!(rejected(&vault, PURPOSE, &bytes).is_empty());
    let mut reordered = second;
    let (first, rest) = reordered[HEADER..].split_at_mut(CHUNK + TAG);
    first.swap_with_slice(&mut rest[..CHUNK + TAG]);
    assert!(rejected(&vault, PURPOSE, &reordered).is_empty());
    Ok(())
}

#[test]
fn enforces_limits_and_rejects_size_mismatches_in_both_directions() -> Result<()> {
    let (vault, _) = Vault::create(PASSPHRASE)?;
    let mut bytes = sealed(&vault, b"abc")?;
    let mut input = bytes.as_slice();
    assert!(
        vault
            .open(PURPOSE, &mut input, 2, io::sink(), &ACTIVE)
            .is_err()
    );
    assert_eq!(input, &bytes[HEADER..]);
    for size in [2, 4, u64::MAX] {
        assert!(
            vault
                .seal(PURPOSE, &b"abc"[..], size, io::sink(), &ACTIVE)
                .is_err()
        );
    }
    bytes[8..16].copy_from_slice(&u64::MAX.to_be_bytes());
    let mut input = bytes.as_slice();
    assert!(
        vault
            .open(PURPOSE, &mut input, u64::MAX, io::sink(), &ACTIVE)
            .is_err()
    );
    assert_eq!(input, &bytes[HEADER..]);
    Ok(())
}

struct Interrupted<'a> {
    data: &'a [u8],
    interrupt: bool,
}

impl Read for Interrupted<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.interrupt = !self.interrupt;
        if self.interrupt {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let len = buf.len().min(5);
        self.data.read(&mut buf[..len])
    }
}

#[test]
fn retries_interrupted_short_reads_including_eof() -> Result<()> {
    let (vault, _) = Vault::create(PASSPHRASE)?;
    let data = b"fragmented text";
    let mut bytes = Vec::new();
    vault.seal(
        PURPOSE,
        Interrupted {
            data,
            interrupt: false,
        },
        data.len() as u64,
        &mut bytes,
        &ACTIVE,
    )?;
    let mut restored = Vec::new();
    vault.open(
        PURPOSE,
        Interrupted {
            data: &bytes,
            interrupt: false,
        },
        u64::MAX,
        &mut restored,
        &ACTIVE,
    )?;
    assert_eq!(restored, data);
    Ok(())
}

#[test]
fn cancellation_stops_before_consuming_the_next_chunk() -> Result<()> {
    struct CancelOnWrite(AtomicBool);
    impl Write for &CancelOnWrite {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.store(true, Ordering::Release);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let (vault, _) = Vault::create(PASSPHRASE)?;
    let bytes = sealed(&vault, &vec![9; CHUNK + 1])?;
    let mut input = bytes.as_slice();
    let cancel = CancelOnWrite(AtomicBool::new(false));
    assert!(
        vault
            .open(PURPOSE, &mut input, u64::MAX, &cancel, &cancel.0)
            .is_err()
    );
    assert_eq!(input.len(), 1 + TAG);
    let mut output = Vec::new();
    assert!(
        vault
            .seal(PURPOSE, io::empty(), 0, &mut output, &cancel.0)
            .is_err()
    );
    assert!(output.is_empty());
    Ok(())
}
