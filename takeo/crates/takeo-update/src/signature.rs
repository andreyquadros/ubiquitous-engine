//! Who made a file, and which one it is.

use crate::{Error, Result};
use minisign_verify::{PublicKey, Signature};
use std::io::Read;
use std::path::Path;

/// `name` is what the file has to be, whatever it is called here.
pub(crate) fn check(file: &Path, name: &str, signature: &str, key: &str) -> Result<()> {
    let bad = |_| Error::Signature;
    let key = PublicKey::decode(key).map_err(bad)?;
    let signature = Signature::decode(signature).map_err(bad)?;
    let mut check = key.verify_stream(&signature).map_err(bad)?;
    let (mut f, mut buf) = (std::fs::File::open(file)?, vec![0; 1 << 20]);
    loop {
        match f.read(&mut buf)? {
            0 => break,
            n => check.update(&buf[..n]),
        }
    }
    check.finalize().map_err(bad)?;
    // `timestamp:1798084124	file:Takeo-0.1.45-macos-arm64.app.tar.gz`, also covered by the signature. Without this, an
    // old version with a known fault, or another product of the same key, could be passed off as the new one.
    let mut said = signature.trusted_comment().split('\t');
    match said.any(|part| part.strip_prefix("file:") == Some(name)) {
        true => Ok(()),
        false => Err(Error::Signature),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use minisign::KeyPair;

    const NAME: &str = "Takeo-0.1.45-macos-arm64.app.tar.gz";

    fn sign(k: &KeyPair, data: &[u8], comment: &str) -> String {
        minisign::sign(Some(&k.pk), &k.sk, data, Some(comment), None)
            .unwrap()
            .to_string()
    }

    #[test]
    fn only_the_right_file_of_the_right_key_passes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("x");
        let data = vec![7; 3 << 20];
        std::fs::write(&file, &data).unwrap();
        let (mine, other) = (
            KeyPair::generate_unencrypted_keypair().unwrap(),
            KeyPair::generate_unencrypted_keypair().unwrap(),
        );
        let key = mine.pk.to_box().unwrap().to_string();
        let good = sign(&mine, &data, &format!("timestamp:1\tfile:{NAME}"));
        check(&file, NAME, &good, &key).unwrap();

        // An old version offered as the new one: the signature is genuine and is of this very file.
        for said in [
            "timestamp:1\tfile:Takeo-0.1.12-macos-arm64.app.tar.gz",
            "timestamp:1\tfile:Takeo-0.1.45-windows-x64-setup.exe",
            "timestamp:1\tfile:ubiqX.app.tar.gz",
            "timestamp:1",
            &format!("timestamp:1\tfile:evil\tnot-file:{NAME}"),
            &format!("file:evil {NAME}"),
        ] {
            let s = sign(&mine, &data, said);
            assert!(
                matches!(check(&file, NAME, &s, &key), Err(Error::Signature)),
                "{said}"
            );
        }
        let changed = good.replace("timestamp:1", "timestamp:2");
        let foreign = sign(&other, &data, &format!("timestamp:1\tfile:{NAME}"));
        for s in [&changed, &foreign, "", "untrusted comment: x\nAAAA\n"] {
            assert!(
                matches!(check(&file, NAME, s, &key), Err(Error::Signature)),
                "{s}"
            );
        }
        assert!(check(&file, NAME, &good, "not a key").is_err());

        let mut bad = data;
        *bad.last_mut().unwrap() ^= 1;
        std::fs::write(&file, &bad).unwrap();
        assert!(matches!(check(&file, NAME, &good, &key), Err(Error::Signature)));
        assert!(matches!(
            check(&dir.path().join("none"), NAME, &good, &key),
            Err(Error::Io(_))
        ));
    }

    /// What `tauri signer sign` writes, which is what the workflow uses: made once with a key that was thrown away.
    #[test]
    fn the_tool_of_the_workflow_is_understood() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("x");
        std::fs::write(&file, "hello\n").unwrap();
        let key = "untrusted comment: minisign public key: 1EF6EC64DDBFB23E\n\
                   RWQ+sr/dZOz2HtdnqzIBeoHTXpp0Z8QsxPAV4AaBLvD54O4kSK8ttE1/\n";
        let signature = "untrusted comment: signature from tauri secret key\n\
            RUQ+sr/dZOz2Hl5q+iC8dqMZwZeaTXktVpqmAzINPBuk4h40uTVT1sI/F1tiWdMROU9zEV/Y621muZ3EebZCkG5xA1PZ7Wm0NAw=\n\
            trusted comment: timestamp:1798084124\tfile:Takeo-0.1.45-macos-arm64.app.tar.gz\n\
            9IXRCmVDxXgrzm6vqofmGuCYoNNpo3xayyzYgr9d5xj+yferccCfcBShE6Qwv37/02c34QQm+Ovdqy5tiZhrCA==\n";
        check(&file, NAME, signature, key).unwrap();
        assert!(check(&file, "Takeo-0.1.46-macos-arm64.app.tar.gz", signature, key).is_err());
    }
}
