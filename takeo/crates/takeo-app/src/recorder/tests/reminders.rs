//! What was forgotten is turned on in the middle of the recording, by somebody who reads and presses.

use super::*;
use takeo_capture::Extra;

/// Runs the windows until something on the screen has these words, or until nothing has.
fn wait(h: &mut Harness<Desk>, what: &str, there: bool) {
    for _ in 0..600 {
        h.run_steps(1);
        if sees(h, what) == there {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("{what:?} on the screen: never {there}");
}
/// How long the recording is.
fn at(h: &Harness<Desk>, seconds: i64) {
    h.state().fake.status.lock().elapsed = seconds * 1_000_000;
}
fn added(h: &Harness<Desk>) -> Vec<Extra> {
    let all = said(h).into_iter();
    all.filter_map(|s| match s {
        Said::Added(what) => Some(what),
        _ => None,
    })
    .collect()
}
/// A recording in its first seconds, with or without each thing.
fn begin(h: &mut Harness<Desk>, mic: bool, camera: bool, system: bool) -> Arc<Shared> {
    {
        let sh = shared(h);
        let mut s = sh.state();
        (s.prefs.mic_on, s.prefs.camera_on, s.prefs.system_audio) = (mic, camera, system);
    }
    at(h, 2);
    let sh = start(h);
    h.run_steps(2);
    sh
}

#[test]
fn what_was_forgotten_is_turned_on_in_the_middle_of_the_recording() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    // The one that was chosen, and not the first.
    shared(&h).state().prefs.mic = Some("mac".into());
    let sh = begin(&mut h, false, false, false);
    at(&h, 60);
    let waits = h.state().fake.add_waits.clone();
    let prefs = |sh: &Shared| {
        let s = sh.state();
        (s.prefs.camera_on, s.prefs.mic_on, s.prefs.system_audio)
    };
    for (sign, what, then) in [
        (
            "Ligar o microfone",
            Extra::Mic("mac".into()),
            (false, true, false),
        ),
        ("Gravar o som", Extra::System, (false, true, true)),
        ("Ligar a câmera", Extra::Camera("cam".into()), (true, true, true)),
    ] {
        waits.store(true, Relaxed);
        let before = (added(&h).len(), prefs(&sh));
        click(&mut h, sign);
        until(&mut h, "asked for", |d| {
            d.fake.said.lock().last() == Some(&Said::Added(what.clone()))
        });
        // While it comes there is a sign of waiting, and nothing to press again.
        assert!(sees(&h, "Ligando…") && !sees(&h, sign));
        sh.ask_for(what.clone());
        h.run_steps(10);
        assert_eq!((added(&h).len(), prefs(&sh)), (before.0 + 1, before.1));
        waits.store(false, Relaxed);
        until(&mut h, "on", |_| prefs(&sh) == then);
        h.run_steps(2);
        assert!(!sees(&h, "Ligando…") && !sees(&h, sign));
    }
    // The levels, and the image of the person.
    for (role, name) in [
        (Role::Meter, "microfone"),
        (Role::Meter, "som do computador"),
        (Role::Button, "Câmera: esconder minha imagem"),
    ] {
        h.get_by_role_and_label(role, name);
    }
    assert!(sees(&h, "Minha imagem na câmera"));
    // It goes on into the next recording.
    until(&mut h, "kept", |d| {
        d.settings.record.mic_on && d.settings.record.camera_on
    });
}

#[test]
fn what_does_not_turn_on_says_why_and_may_be_tried_again() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = begin(&mut h, true, false, true);
    h.state().fake.add_fails.store(true, Relaxed);
    // The same failure is told each time.
    for n in 1..=2 {
        click(&mut h, "Ligar a câmera");
        until(&mut h, "told", |_| sh.state().status.warnings.len() == n);
        let mut s = sh.state();
        let (_, why) = s.notice.take().map(|(tone, text, _)| (tone, text)).unwrap();
        assert_eq!(why, "a câmera não ligou: o dispositivo não está conectado");
        assert!(
            !s.prefs.camera_on && !camera::shown(&s),
            "an empty image over the lesson"
        );
        drop(s);
        h.run_steps(2);
    }
    h.state().fake.add_fails.store(false, Relaxed);
    click(&mut h, "Ligar a câmera");
    until(&mut h, "on", |_| sh.state().prefs.camera_on);
}

/// A warning does not say what it is about.
#[test]
fn what_comes_on_after_something_else_failed_is_remembered_too() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = begin(&mut h, false, false, true);
    let waits = h.state().fake.add_waits.clone();
    waits.store(true, Relaxed);
    click(&mut h, "Ligar o microfone");
    wait(&mut h, "Ligando…", true);
    let why = "a câmera não ligou: o dispositivo não está conectado";
    h.state().fake.status.lock().warnings.push(why.into());
    wait(&mut h, "Ligando…", false);
    assert!(sees(&h, "Ligar o microfone"), "nobody waits for ever");
    waits.store(false, Relaxed);
    until(&mut h, "on", |_| sh.state().parts.mic);
    let s = sh.state();
    assert_eq!((s.prefs.mic_on, s.devices.mic.as_deref()), (true, Some("yeti")));
}

#[test]
fn without_the_permission_it_is_asked_for_and_then_goes_on() {
    let _turn = speak(Lang::PtBr);
    let fake = Fake {
        denied: Mutex::new(vec![Permission::Microphone]),
        answer_waits: true.into(),
        ..Default::default()
    };
    let mut h = desk(fake, Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = begin(&mut h, false, true, true);
    click(&mut h, "Ligar o microfone");
    assert_eq!(*h.state().fake.requested.lock(), [Permission::Microphone]);
    assert_eq!(added(&h), []);
    // The person says yes, to the system.
    h.state().fake.denied.lock().clear();
    until(&mut h, "on", |_| sh.state().prefs.mic_on);
    assert_eq!(added(&h), [Extra::Mic("yeti".into())]);
}

#[test]
fn starting_over_keeps_what_came_on_in_the_middle() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = begin(&mut h, false, false, true);
    let waits = h.state().fake.add_waits.clone();
    click(&mut h, "Ligar o microfone");
    until(&mut h, "on", |_| sh.state().parts.mic);
    // This one is still on its way: it may be the one that does not turn on.
    waits.store(true, Relaxed);
    click(&mut h, "Ligar a câmera");
    until(&mut h, "asked for", |d| {
        d.fake.said.lock().last() == Some(&Said::Added(Extra::Camera("cam".into())))
    });
    click(&mut h, "Reiniciar");
    h.get_by_label("Recomeçar").click();
    starts(&mut h, 2);
    let all = said(&h);
    let last = all.iter().rfind(|s| matches!(s, Said::Started(..)));
    let Some(Said::Started(_, camera, mic, true)) = last else {
        panic!("{last:?}")
    };
    assert_eq!((camera.as_deref(), mic.as_deref()), (None, Some("yeti")));
}
