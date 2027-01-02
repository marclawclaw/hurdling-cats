//! With a real keyring only under `experiments/matrix/keyring.sh`, which makes one and sets KEYRING, or UNNAMED too if none
//! of its collections is the default one. Without it, this is a computer that has none: whoever runs this is never asked
//! for theirs.

use hurdling_cats_interface::keys::{KeyIn, Place, keyring_present};
use std::fs;

#[test]
fn a_key_is_kept_and_moves_to_the_keyring_once_there_is_one() {
    let bus = std::env::var_os("DBUS_SESSION_BUS_ADDRESS");
    let real = std::env::var_os("KEYRING").is_some();
    let no_keyring = || unsafe { std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent") };
    let dir = std::env::temp_dir().join(format!("keys-test-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let (file, note) = (dir.join("key"), dir.join("note"));
    let place = |id: &str| Place { dir: dir.clone(), label: "Hurdling Cats: test", protocol: "test", id: id.into() };
    let load = |id, key_in| place(id).load(key_in, (&note, b"moved"));

    no_keyring();
    assert!(!keyring_present());
    let (key, key_in) = place("a").create().unwrap();
    assert_eq!((key_in, fs::read(&file).unwrap()), (KeyIn::File, key.to_vec()));
    assert_eq!(load("a", KeyIn::File), Ok((key, KeyIn::File)));
    assert!(!note.exists());
    assert!(load("a", KeyIn::Keyring).is_err());

    if let (true, Some(bus)) = (real, bus) {
        unsafe { std::env::set_var("DBUS_SESSION_BUS_ADDRESS", bus) };
        assert_eq!(load("a", KeyIn::File), Ok((key, KeyIn::Keyring)));
        assert_eq!((file.exists(), fs::read(&note).unwrap()), (false, b"moved".to_vec()));
        // Interrupted before the file was gone.
        fs::write(&file, key).unwrap();
        assert_eq!(load("a", KeyIn::Keyring), Ok((key, KeyIn::Keyring)));
        assert!(!file.exists());

        let (other, key_in) = place("b").create().unwrap();
        assert_eq!((key_in, file.exists()), (KeyIn::Keyring, false));
        assert_ne!(other, key);
        assert_eq!(load("b", KeyIn::Keyring), Ok((other, KeyIn::Keyring)));
        place("b").delete().unwrap();
        assert!(load("b", KeyIn::Keyring).is_err());
        assert!(load("a", KeyIn::Keyring).is_ok());
        place("a").delete().unwrap();
    }
    fs::remove_dir_all(&dir).unwrap();
}
