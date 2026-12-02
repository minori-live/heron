use super::application_input;
use std::{
    io::{Read, Write},
    os::windows::{ffi::OsStrExt, process::CommandExt},
    process::{Command, Stdio},
};
use windows_sys::Win32::Media::Audio::{
    PlaySoundW, SND_ASYNC, SND_FILENAME, SND_LOOP, SND_NODEFAULT,
};

#[test]
#[ignore = "requires Windows process loopback and a local WASAPI render endpoint"]
fn windows_process_loopback_records_two_regions_from_owned_fixture() {
    let executable = std::env::current_exe().unwrap();
    let root = tempfile::tempdir_in(executable.parent().unwrap()).unwrap();
    let fixture = root.path().join("HeronSilentCaptureFixture.exe");
    std::fs::hard_link(executable, &fixture).unwrap();
    let mut child = Command::new(fixture)
        .args([
            "--ignored",
            "--exact",
            "studio::record::tests::application::windows::emit_silence",
        ])
        .env("HERON_TEST_SILENT_FIXTURE", root.path())
        .stdin(Stdio::piped())
        .creation_flags(0x0800_0000)
        .spawn()
        .unwrap();
    let pid = child.id();
    let outcome = std::panic::catch_unwind(move || {
        crate::tasks::run_ui_test(move || application_input(Some(pid)));
    });
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
    if let Err(error) = outcome {
        std::panic::resume_unwind(error);
    }
}

#[test]
#[ignore = "owned silent process for the Windows loopback test"]
fn emit_silence() {
    let Some(root) = std::env::var_os("HERON_TEST_SILENT_FIXTURE") else {
        return;
    };
    let path = std::path::Path::new(&root).join("Silence.wav");
    {
        let mut wav = std::fs::File::create(&path).unwrap();
        let length = 192_000u32;
        wav.write_all(b"RIFF").unwrap();
        wav.write_all(&(length + 36).to_le_bytes()).unwrap();
        wav.write_all(b"WAVEfmt \x10\x00\x00\x00\x01\x00\x02\x00\x80\xbb\x00\x00\x00\xee\x02\x00\x04\x00\x10\x00data").unwrap();
        wav.write_all(&length.to_le_bytes()).unwrap();
        wav.write_all(&vec![0; length as usize]).unwrap();
    }
    let filename: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: the terminated UTF-16 path stays alive for the whole stream.
    let playing = unsafe {
        PlaySoundW(
            filename.as_ptr(),
            std::ptr::null_mut(),
            SND_FILENAME | SND_NODEFAULT | SND_LOOP | SND_ASYNC,
        )
    };
    assert_ne!(playing, 0);
    // The parent closes this pipe on completion, panic or process exit.
    std::io::stdin().read_exact(&mut [0u8]).unwrap_err();
}
