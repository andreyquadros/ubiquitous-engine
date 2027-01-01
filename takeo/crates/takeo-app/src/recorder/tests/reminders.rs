//! What is being left out of the video is said while there is still time, to somebody who reads and presses.

use super::*;
use crate::selftest::person;
use takeo_capture::{Extra, Missing};

const MUTED: &str = "O microfone não está captando nada. Ele pode estar mudo.";
const NO_VOICE: &str = "Não estou ouvindo a sua voz neste microfone.";
const PLAYING: &str = "O computador está tocando som, e ele não está sendo gravado.";
const DARK: &str = "A câmera está sem imagem. Ela pode estar tampada.";
const VOICELESS: &str = "Gravando sem a sua voz.";
const IMAGELESS: &str = "Gravando sem a sua imagem.";
const FINE: &str = "Tudo bem assim";
/// Names get as long as this.
const LONG: &str = "Matriz de microfones (Tecnologia Inteligente de Som para microfones digitais)";
/// The smallest display that has to hold everything.
const SMALL: Vec2 = vec2(1280.0, 720.0);

/// A whole display, with our windows where the system would have them.
const PLACED: Paint = |ui, sh| {
    let (bar, face, shown, drawing) = {
        let s = sh.state();
        (s.bar.at, s.face.at, camera::shown(&s), bar::embedded(&s))
    };
    if drawing {
        return overlay::contents(ui, sh);
    }
    let told = place_of(ui.ctx(), sh);
    let mut piece = |r: Rect, contents: &dyn Fn(&mut egui::Ui)| {
        let r = egui::Rect::from_min_size(egui::pos2(r.x, r.y), vec2(r.w, r.h));
        ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| contents(ui));
    };
    if shown {
        piece(face, &|ui| {
            camera::contents(ui, sh);
        });
    }
    piece(bar, &|ui| {
        bar::contents(ui, sh);
    });
    if let Some(at) = told {
        piece(at, &|ui| notice::contents(ui, sh));
    }
};
/// Where the notice is, when there is one.
fn place_of(ctx: &egui::Context, sh: &Shared) -> Option<Rect> {
    let s = sh.state();
    let n = notice::Notice::now(&s).filter(|_| notice::wanted(&s))?;
    Some(notice::position(&s, n.size(ctx), 1.0, None))
}
fn small_display() -> Fake {
    Fake {
        displays: Mutex::new(vec![display(1, "", Rect::new(0.0, 0.0, 1280.0, 720.0), 1.0)]),
        ..Default::default()
    }
}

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
/// The words of the notice. Never two at a time.
fn told(h: &Harness<Desk>) -> Option<String> {
    let mut all = h.query_all_by_role(Role::Alert);
    let first = all.next().and_then(|n| n.accesskit_node().label());
    assert!(all.next().is_none(), "two at a time");
    first
}
fn tells(h: &mut Harness<Desk>, what: Option<&str>) {
    for _ in 0..600 {
        h.run_steps(1);
        let now = told(h);
        if now.is_some() == what.is_some() && now.unwrap_or_default().starts_with(what.unwrap_or_default()) {
            // What is pressed as soon as it comes was meant for something else.
            return h.run_steps(3);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("never told {what:?}, but {:?}", told(h));
}
/// Time for the recording to say the same some more times.
fn stays_quiet(h: &mut Harness<Desk>) {
    for _ in 0..30 {
        h.run_steps(1);
        assert_eq!(told(h), None);
        std::thread::sleep(Duration::from_millis(10));
    }
}
fn missing(h: &Harness<Desk>, all: &[Missing]) {
    h.state().fake.status.lock().missing = all.to_vec();
}
/// How long the recording is, once the windows know it.
fn at(h: &mut Harness<Desk>, seconds: i64) {
    let time = seconds * 1_000_000;
    h.state().fake.status.lock().elapsed = time;
    let sh = shared(h);
    until(h, "the time", |_| {
        let s = sh.state();
        s.phase != Phase::Recording || s.status.elapsed == time
    });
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
fn back(h: &mut Harness<Desk>) {
    let sh = shared(h);
    sh.discard();
    until(h, "back", |_| sh.state().phase == Phase::Setup);
}

// ------------------------------------------------------------------------------------- the card

#[test]
fn the_card_says_what_is_missing_without_being_asked() {
    for (l, lang) in LANGS {
        let _turn = speak(lang);
        let [muted, dark, plays, turn_on] = match lang {
            Lang::PtBr => [
                "O microfone está mudo. Tire do mudo ou troque.",
                "A imagem está escura: a câmera pode estar tampada.",
                "O computador está tocando som agora, e ele vai ficar de fora.",
                "Ligar",
            ],
            Lang::En => [
                "The mic is muted. Unmute it or choose another.",
                "The picture is dark: the camera may be covered.",
                "The computer is playing sound now, and it will be left out.",
                "Turn on",
            ],
        };
        for (size, ppp) in [
            (setup::SIZE, 1.0),
            (setup::SIZE, 2.0),
            (vec2(setup::SIZE.x, 440.0), 1.5),
        ] {
            let fake = Fake {
                voice: loud(0.0),
                dark: true.into(),
                ..Default::default()
            };
            let mut h = desk(fake, lang, size, ppp, FRONT);
            let sh = shared(&h);
            sh.state().prefs.system_audio = false;
            until(&mut h, "alive", |_| {
                let s = sh.state();
                s.look == Look::Live && s.picture.is_some()
            });
            for words in [muted, dark, plays] {
                wait(&mut h, words, true);
            }
            h.run_steps(2);
            look(&mut h, &format!("card-missing-{l}-{}-{ppp}", size.y));
            assert!(sh.state().trial.is_none(), "nobody tested it");
            // Each one leaves by itself.
            *h.state().fake.voice.lock() = 0.2;
            wait(&mut h, muted, false);
            let (w, tall, px) = person(0);
            sh.view.show(w, tall, px);
            wait(&mut h, dark, false);
            assert!(sees(&h, plays));
            click(&mut h, turn_on);
            assert!(sh.state().prefs.system_audio && !sees(&h, plays));
            until(&mut h, "heard", |_| sh.system.lock().is_some());
        }
    }
}

/// On the smallest card too, without looking for it.
#[test]
fn the_button_that_records_what_plays_is_in_sight() {
    for (l, lang) in LANGS {
        let _turn = speak(lang);
        let size = vec2(setup::SIZE.x, 440.0);
        let mut h = desk(Fake::default(), lang, size, 1.5, FRONT);
        shared(&h).state().prefs.system_audio = false;
        let act = if l == "pt" { "Ligar" } else { "Turn on" };
        wait(&mut h, act, true);
        h.run_steps(2);
        look(&mut h, &format!("card-plays-{l}"));
        let r = h.get_by_label(act).rect();
        assert!(r.bottom() <= size.y - setup::FOOT, "{r:?}");
    }
}

#[test]
fn before_recording_nobody_has_to_speak() {
    let _turn = speak(Lang::PtBr);
    let fake = Fake {
        voice: loud(0.001),
        ..Default::default()
    };
    let mut h = desk(fake, Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = shared(&h);
    until(&mut h, "open", |_| sh.meter.lock().is_some());
    // Half a minute of it.
    h.run_steps(120);
    assert_eq!(sh.state().status.missing, []);
    assert!(sees(&h, "Fale e veja a barra se mexer."));
}

#[test]
fn what_is_off_is_not_opened_to_be_watched() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = shared(&h);
    let open = |sh: &Shared| (sh.meter.lock().is_some(), sh.system.lock().is_some());
    until(&mut h, "all open", |_| {
        open(&sh) == (true, true) && sh.state().look == Look::Live
    });
    click(&mut h, "Gravar com a câmera");
    click(&mut h, "Gravar o microfone");
    click(&mut h, "Gravar o som do computador");
    // The computer is the exception: it is heard to know whether something plays.
    until(&mut h, "closed", |d| {
        open(&sh) == (false, true) && d.fake.said.lock().last() == Some(&Said::CameraOff)
    });
    wait(&mut h, "O computador está tocando som agora", true);
    // Not even that, for who wants no reminders.
    click(&mut h, "Opções e atalhos");
    click(&mut h, "Avisar quando algo ficar de fora");
    until(&mut h, "deaf", |_| open(&sh) == (false, false));
    click(&mut h, "Voltar");
    h.run_steps(40);
    assert!(!sees(&h, "O computador está tocando som agora"));
    click(&mut h, "Opções e atalhos");
    click(&mut h, "Avisar quando algo ficar de fora");
    until(&mut h, "heard again", |_| open(&sh) == (false, true));
    // Nor without the permission.
    *h.state().fake.denied.lock() = vec![Permission::Screen];
    sh.check_permissions();
    until(&mut h, "not allowed", |_| open(&sh) == (false, false));
    assert!(!sh.state().deaf);
}

#[test]
fn another_microphone_is_heard_from_the_beginning() {
    let _turn = speak(Lang::PtBr);
    let fake = Fake {
        voice: loud(0.0),
        ..Default::default()
    };
    let mut h = desk(fake, Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let muted = "O microfone está mudo.";
    wait(&mut h, muted, true);
    h.get_by_label("Microfone: Yeti Stereo Microphone").click();
    h.run_steps(2);
    click(&mut h, "Microfone do MacBook");
    let sh = shared(&h);
    until(&mut h, "the other one", |_| {
        sh.meter.lock().as_ref().is_some_and(|m| m.0 == "mac")
    });
    h.run_steps(2);
    assert!(!sees(&h, muted), "of this one nothing is known yet");
    wait(&mut h, muted, true);
}

#[test]
fn what_our_own_test_plays_is_not_sound_left_out() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = shared(&h);
    sh.state().prefs.system_audio = false;
    *h.state().fake.system.lock() = 0.0;
    h.state().fake.play_waits.store(true, Relaxed);
    until(&mut h, "open", |_| sh.meter.lock().is_some());
    click(&mut h, "Testar");
    until(&mut h, "listening", |_| {
        matches!(sh.state().trial, Some(Trial::Listen { .. }))
    });
    *h.state().fake.system.lock() = 0.5;
    h.run_steps(40);
    assert!(!sees(&h, "O computador está tocando som agora"));
    *h.state().fake.system.lock() = 0.0;
    h.state().fake.play_waits.store(false, Relaxed);
    until(&mut h, "tested", |_| sh.state().trial == Some(Trial::Done));
}

#[test]
fn what_goes_into_the_video_is_plain_beside_the_button() {
    for (l, lang) in LANGS {
        let _turn = speak(lang);
        let [all, voice, none] = match lang {
            Lang::PtBr => [
                "Vai para o vídeo: câmera, microfone, som do computador.",
                "Vai para o vídeo: microfone. Fica de fora: câmera, som do computador.",
                "Fica de fora: câmera, microfone, som do computador.",
            ],
            Lang::En => [
                "Goes into the video: camera, microphone, computer sound.",
                "Goes into the video: microphone. Stays out: camera, computer sound.",
                "Stays out: camera, microphone, computer sound.",
            ],
        };
        for ppp in [1.0, 2.0] {
            let mut h = desk(Fake::default(), lang, setup::SIZE, ppp, FRONT);
            let sh = shared(&h);
            *h.state().fake.system.lock() = 0.0;
            until(&mut h, "alive", |_| {
                let s = sh.state();
                s.look == Look::Live && s.picture.is_some()
            });
            h.get_by_label(all);
            {
                let mut s = sh.state();
                (s.prefs.camera_on, s.prefs.system_audio) = (false, false);
            }
            h.run_steps(2);
            h.get_by_label(voice);
            look(&mut h, &format!("card-signs-{l}-{ppp}"));
            sh.state().prefs.mic_on = false;
            h.run_steps(2);
            h.get_by_label(none);
            look(&mut h, &format!("card-nothing-{l}-{ppp}"));
            // Wanted, but it cannot be: there is none, or the system does not allow it.
            {
                let mut s = sh.state();
                (s.prefs.camera_on, s.prefs.mic_on) = (true, true);
                (s.prefs.system_audio, s.cameras) = (true, vec![]);
                s.missing = vec![Permission::Microphone];
            }
            let s = sh.state();
            let parts = signs::Part::ALL.map(|p| p.within(s.chosen_parts()));
            assert_eq!(parts, [false, false, true]);
        }
    }
}

#[test]
fn the_countdown_leaves_time_to_see_what_stays_out() {
    for (l, lang) in LANGS {
        let _turn = speak(lang);
        let out = match lang {
            Lang::PtBr => "Vai para o vídeo: câmera, som do computador. Fica de fora: microfone.",
            Lang::En => "Goes into the video: camera, computer sound. Stays out: microphone.",
        };
        for ppp in [1.0, 2.0] {
            let mut h = desk(small_display(), lang, SMALL, ppp, |ui, sh| {
                overlay::contents(ui, sh)
            });
            let sh = shared(&h);
            until(&mut h, "displays", |_| !sh.state().displays.is_empty());
            {
                let mut s = sh.state();
                (s.prefs.mic_on, s.prefs.countdown) = (false, 5);
            }
            sh.record();
            h.run_steps(2);
            h.get_by_label(out);
            look(&mut h, &format!("countdown-signs-{l}-{ppp}"));
            back(&mut h);
        }
    }
}
/// Nothing is measured while it counts, and a microphone that was muted on the card still is.
#[test]
fn the_countdown_does_not_forget_what_is_wrong() {
    const WRONG: &str = "Com problema: microfone.";
    let _turn = speak(Lang::PtBr);
    let fake = Fake {
        voice: loud(0.0),
        ..small_display()
    };
    let mut h = desk(fake, Lang::PtBr, SMALL, 1.0, |ui, sh| {
        let counting = matches!(sh.state().phase, Phase::Countdown { .. });
        if counting {
            overlay::contents(ui, sh);
        } else {
            FRONT(ui, sh);
        }
    });
    let sh = shared(&h);
    wait(&mut h, WRONG, true);
    // A slow machine draws little in a second.
    sh.state().prefs.countdown = 3;
    sh.record();
    h.run_steps(2);
    look(&mut h, "countdown-wrong");
    assert!(sees(&h, WRONG));
    // The recording finds out by itself, and until then has nothing to say.
    until(&mut h, "recording", |_| sh.state().phase == Phase::Recording);
    stays_quiet(&mut h);
}

// --------------------------------------------------------------------------------- the controls

#[test]
fn what_was_forgotten_is_turned_on_in_the_middle_of_the_recording() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    // The one that was chosen, and not the first.
    shared(&h).state().prefs.mic = Some("mac".into());
    let sh = begin(&mut h, false, false, false);
    at(&mut h, 60);
    tells(&mut h, None);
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
    at(&mut h, 60);
    tells(&mut h, None);
    h.state().fake.add_fails.store(true, Relaxed);
    // The same failure is told each time.
    for n in 1..=2 {
        click(&mut h, "Ligar a câmera");
        tells(
            &mut h,
            Some("A câmera não ligou: o dispositivo não está conectado."),
        );
        let s = sh.state();
        assert_eq!((s.status.warnings.len(), s.prefs.camera_on), (n, false));
        assert!(!camera::shown(&s), "an empty image over the lesson");
        drop(s);
        h.get_by_label("Ligar a câmera");
        sh.state().notice = None;
        tells(&mut h, None);
    }
    h.state().fake.add_fails.store(false, Relaxed);
    click(&mut h, "Ligar a câmera");
    wait(&mut h, "Minha imagem na câmera", true);
    assert!(sh.state().prefs.camera_on);
}

#[test]
fn what_else_goes_wrong_does_not_stop_what_is_on_its_way() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = begin(&mut h, false, false, true);
    let waits = h.state().fake.add_waits.clone();
    waits.store(true, Relaxed);
    click_first(&mut h, "Ligar o microfone");
    wait(&mut h, "Ligando…", true);
    let why = "a câmera não ligou: o dispositivo não está conectado";
    h.state().fake.status.lock().warnings.push(why.into());
    tells(
        &mut h,
        Some("A câmera não ligou: o dispositivo não está conectado."),
    );
    assert!(sees(&h, "Ligando…") && !sees(&h, "Ligar o microfone"));
    waits.store(false, Relaxed);
    until(&mut h, "on", |_| sh.state().parts.mic);
    let s = sh.state();
    assert_eq!((s.prefs.mic_on, s.devices.mic.as_deref()), (true, Some("yeti")));
}

/// Otherwise the next take, or this one started over, would go back to the one that was unplugged.
#[test]
fn the_new_microphone_stays_chosen_when_the_old_one_is_unplugged_meanwhile() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = begin(&mut h, true, true, true);
    missing(&h, &[Missing::Muted]);
    tells(&mut h, Some(MUTED));
    let waits = h.state().fake.add_waits.clone();
    waits.store(true, Relaxed);
    click(&mut h, "Trocar de microfone");
    h.run_steps(3);
    click(&mut h, "Microfone do MacBook");
    let gone = "o microfone foi desconectado";
    h.state().fake.status.lock().warnings.push(gone.into());
    tells(&mut h, Some("O microfone foi desconectado."));
    waits.store(false, Relaxed);
    until(&mut h, "on", |_| sh.state().status.missing.is_empty());
    let s = sh.state();
    let now = (s.prefs.mic.as_deref(), s.devices.mic.as_deref());
    assert_eq!(now, (Some("mac"), Some("mac")));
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
    begin(&mut h, false, true, true);
    at(&mut h, 60);
    tells(&mut h, None);
    click(&mut h, "Ligar o microfone");
    tells(&mut h, Some("Libere o microfone para gravar a sua voz."));
    assert_eq!(*h.state().fake.requested.lock(), [Permission::Microphone]);
    assert_eq!(added(&h), []);
    // The person says yes, to the system.
    h.state().fake.denied.lock().clear();
    until(&mut h, "asked for", |d| {
        d.fake.said.lock().last() == Some(&Said::Added(Extra::Mic("yeti".into())))
    });
    let sh = shared(&h);
    until(&mut h, "on", |_| sh.state().prefs.mic_on);
}

#[test]
fn what_is_not_connected_has_no_button_until_it_is() {
    let _turn = speak(Lang::PtBr);
    let fake = Fake {
        mics: Default::default(),
        cameras: Default::default(),
        ..Default::default()
    };
    let mut h = desk(fake, Lang::PtBr, setup::SIZE, 1.0, FRONT);
    // They were wanted, and there was none.
    begin(&mut h, true, true, true);
    let none = "Gravando sem a sua voz: nenhum microfone está conectado.";
    tells(&mut h, Some(none));
    h.get_by_label("Sem microfone");
    for button in ["Ligar o microfone", "Ligar a câmera"] {
        assert!(!sees(&h, button), "{button}");
    }
    let camera = h.get_by_label("Câmera: não está nesta gravação");
    assert!(camera.accesskit_node().is_disabled());
    // Somebody plugs both in.
    let d = h.state();
    d.fake.mics.lock().push(device("usb", "Headset", true));
    d.fake.cameras.lock().push(device("cam", "Webcam", true));
    tells(&mut h, Some("Gravando sem a sua voz e sem a sua imagem."));
    let sign = "Ligar o microfone";
    assert_eq!(h.query_all_by_label(sign).count(), 2, "on the controls too");
}

// ---------------------------------------------------------------------------------- the notices

#[test]
fn recording_without_the_voice_or_the_image_is_said_once() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let fine = |h: &Harness<Desk>| {
        let r = &h.state().settings.record;
        (r.no_mic_is_fine, r.no_camera_is_fine)
    };
    // With everything on there is nothing to say.
    begin(&mut h, true, true, true);
    stays_quiet(&mut h);
    back(&mut h);
    begin(&mut h, true, false, true);
    tells(&mut h, Some(IMAGELESS));
    assert_eq!(h.query_all_by_label("Ligar a câmera").count(), 2);
    assert_eq!(h.query_all_by_label("Ligar o microfone").count(), 0);
    click(&mut h, FINE);
    stays_quiet(&mut h);
    assert_eq!(fine(&h), (false, true));
    // Who always records without a camera is asked once: in this recorder and in the next ones.
    back(&mut h);
    begin(&mut h, true, false, true);
    stays_quiet(&mut h);
    back(&mut h);
    let sh = reopen(&mut h, None);
    until(&mut h, "listed", |_| sh.state().listed);
    begin(&mut h, false, false, true);
    // The voice is another matter.
    tells(&mut h, Some(VOICELESS));
    click(&mut h, FINE);
    assert_eq!(fine(&h), (true, true));
    back(&mut h);
    // Turned on once more, and then forgotten.
    click(&mut h, "Gravar com a câmera");
    assert_eq!(fine(&h), (true, false));
    click(&mut h, "Gravar com a câmera");
    begin(&mut h, false, false, true);
    tells(&mut h, Some(IMAGELESS));
}

#[test]
fn both_are_said_in_one_sentence_and_turned_on_one_by_one() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = begin(&mut h, false, false, true);
    tells(&mut h, Some("Gravando sem a sua voz e sem a sua imagem."));
    // The notice comes after the controls, which have the same words.
    let press = |h: &mut Harness<Desk>, what: &str| {
        h.query_all_by_label(what).last().unwrap().click();
        h.run_steps(2);
    };
    at(&mut h, 11);
    press(&mut h, "Ligar o microfone");
    tells(&mut h, Some(IMAGELESS));
    until(&mut h, "on", |_| sh.state().parts.mic);
    assert_eq!(added(&h), [Extra::Mic("yeti".into())]);
    // The other one did not have its time yet.
    at(&mut h, 20);
    h.run_steps(10);
    tells(&mut h, Some(IMAGELESS));
    press(&mut h, "Ligar a câmera");
    tells(&mut h, None);
    wait(&mut h, "Minha imagem na câmera", true);
    assert_eq!(added(&h).len(), 2);
}

#[test]
fn who_does_not_answer_is_left_alone_after_a_while() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    begin(&mut h, false, true, true);
    tells(&mut h, Some(VOICELESS));
    at(&mut h, 11);
    h.run_steps(10);
    assert!(told(&h).is_some());
    at(&mut h, 13);
    tells(&mut h, None);
    // It was not answered: the next recording says it again.
    back(&mut h);
    begin(&mut h, false, true, true);
    tells(&mut h, Some(VOICELESS));
}

#[test]
fn a_computer_without_a_camera_is_not_asked_about_one() {
    let _turn = speak(Lang::PtBr);
    let fake = Fake {
        cameras: Default::default(),
        ..Default::default()
    };
    let mut h = desk(fake, Lang::PtBr, setup::SIZE, 1.0, FRONT);
    begin(&mut h, true, true, true);
    stays_quiet(&mut h);
    back(&mut h);
    begin(&mut h, false, false, true);
    tells(&mut h, Some(VOICELESS));
}

#[test]
fn sound_that_is_being_left_out_is_recorded_from_the_notice() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = begin(&mut h, true, true, false);
    stays_quiet(&mut h);
    missing(&h, &[Missing::Playing]);
    tells(&mut h, Some(PLAYING));
    // The video ended by itself.
    missing(&h, &[]);
    tells(&mut h, None);
    missing(&h, &[Missing::Playing]);
    tells(&mut h, Some(PLAYING));
    click(&mut h, "Deixar assim");
    stays_quiet(&mut h);
    // The sign stays, for who changes their mind.
    let sign = h.get_by_label("Gravar o som");
    assert_eq!(sign.accesskit_node().role(), Role::Button);
    // For this recording only.
    back(&mut h);
    begin(&mut h, true, true, false);
    missing(&h, &[Missing::Playing]);
    tells(&mut h, Some(PLAYING));
    h.query_all_by_label("Gravar o som").last().unwrap().click();
    tells(&mut h, None);
    until(&mut h, "on", |_| sh.state().prefs.system_audio);
    assert_eq!(added(&h), [Extra::System]);
}

#[test]
fn a_muted_microphone_is_changed_for_another_by_its_name() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = begin(&mut h, true, true, true);
    missing(&h, &[Missing::Muted]);
    tells(&mut h, Some(MUTED));
    assert!(told(&h).unwrap().ends_with("Em uso: Yeti Stereo Microphone"));
    click(&mut h, "Trocar de microfone");
    // Only the others, and a way back.
    tells(&mut h, Some("Qual microfone?"));
    h.get_by_role_and_label(Role::Button, "Microfone do MacBook");
    assert!(h.query_by_label("Yeti Stereo Microphone").is_none());
    click(&mut h, "Voltar");
    tells(&mut h, Some(MUTED));
    // One that does not turn on: the one before goes on, and so does the notice.
    h.state().fake.add_fails.store(true, Relaxed);
    click(&mut h, "Trocar de microfone");
    h.run_steps(3);
    click(&mut h, "Microfone do MacBook");
    tells(&mut h, Some("O microfone não ligou"));
    assert_eq!(sh.state().prefs.mic, None);
    sh.state().notice = None;
    tells(&mut h, Some(MUTED));
    h.state().fake.add_fails.store(false, Relaxed);
    click(&mut h, "Trocar de microfone");
    h.run_steps(3);
    click(&mut h, "Microfone do MacBook");
    tells(&mut h, None);
    until(&mut h, "changed", |d| {
        d.settings.record.mic.as_deref() == Some("mac")
    });
    assert_eq!(added(&h), [Extra::Mic("mac".into()), Extra::Mic("mac".into())]);
    assert!(sh.state().parts.mic, "it was on all the time");
    // That one is muted too: now the first one is the other.
    missing(&h, &[Missing::Muted]);
    tells(&mut h, Some(MUTED));
    click(&mut h, "Trocar de microfone");
    h.get_by_role_and_label(Role::Button, "Yeti Stereo Microphone");
}

#[test]
fn with_a_single_microphone_the_notice_says_what_to_look_at() {
    let _turn = speak(Lang::PtBr);
    let fake = Fake {
        mics: Mutex::new(vec![device("mac", "Microfone do MacBook", true)]),
        ..Default::default()
    };
    let mut h = desk(fake, Lang::PtBr, setup::SIZE, 1.0, FRONT);
    begin(&mut h, true, true, true);
    for (what, words, more) in [
        (Missing::Muted, MUTED, "Procure um botão de mudo"),
        (Missing::NoVoice, NO_VOICE, "Fale mais perto dele"),
    ] {
        missing(&h, &[what]);
        tells(&mut h, Some(words));
        assert!(sees(&h, more) && !sees(&h, "Trocar de microfone"), "{what:?}");
    }
    // On one that was unplugged there is nothing to look for.
    h.state().fake.mics.lock().clear();
    tells(
        &mut h,
        Some("Gravando sem a sua voz: nenhum microfone está conectado."),
    );
    assert!(!sees(&h, "Fale mais perto dele"));
    // One that is plugged in now is a way out.
    let mics = &h.state().fake.mics;
    mics.lock().push(device("usb", "Headset", false));
    wait(&mut h, "Trocar de microfone", true);
}

#[test]
fn what_was_answered_does_not_come_back_but_its_sign_stays() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    begin(&mut h, true, true, true);
    for (what, words, answer) in [
        (Missing::NoVoice, NO_VOICE, FINE),
        (Missing::Muted, MUTED, FINE),
        (Missing::Dark, DARK, "Entendi"),
    ] {
        missing(&h, &[what]);
        tells(&mut h, Some(words));
        click(&mut h, answer);
        stays_quiet(&mut h);
        // It stopped, and began again.
        missing(&h, &[]);
        h.run_steps(10);
        std::thread::sleep(Duration::from_millis(200));
        missing(&h, &[what]);
        stays_quiet(&mut h);
        if what != Missing::Dark {
            // On the controls it goes on, in the words of the notice, for who wants to know.
            click(&mut h, words);
            tells(&mut h, Some(words));
            click(&mut h, answer);
            stays_quiet(&mut h);
        }
    }
}

#[test]
fn one_thing_at_a_time_and_the_worst_first() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = begin(&mut h, true, false, false);
    missing(&h, &[Missing::Muted, Missing::Playing]);
    // What passes goes over it, and then it is there again.
    sh.mark();
    tells(&mut h, Some("Zoom marcado aqui"));
    sh.state().notice = None;
    for (words, answer) in [(MUTED, FINE), (IMAGELESS, FINE), (PLAYING, "Deixar assim")] {
        tells(&mut h, Some(words));
        click(&mut h, answer);
    }
    stays_quiet(&mut h);
}

#[test]
fn what_is_pressed_as_it_comes_was_meant_for_something_else() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    begin(&mut h, true, true, true);
    missing(&h, &[Missing::Dark]);
    for _ in 0..600 {
        h.run_steps(1);
        if told(&h).is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let pos = h.get_by_label("Entendi").rect().center();
    let press = |h: &mut Harness<Desk>| {
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let all = [egui::Event::PointerMoved(pos), button(true), button(false)];
        h.input_mut().events.extend(all);
        h.run_steps(1);
    };
    press(&mut h);
    h.run_steps(1);
    assert!(told(&h).is_some());
    press(&mut h);
    h.run_steps(1);
    assert_eq!(told(&h), None);
}

#[test]
fn a_notice_with_buttons_takes_the_clicks_and_never_the_keyboard() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, NONE);
    let sh = begin(&mut h, true, true, true);
    let mut screen = Desktop::new();
    let mut now = |sh: &Arc<Shared>| {
        assert_eq!(screen.declare(|ctx| notice::show(ctx, sh)), ["notice"]);
        let w = &screen.out.viewport_output[&notice_id()];
        let b = &w.builder;
        assert_eq!(b.active, Some(false));
        let (drawn, asked) = Desktop::new().pass(notice_id(), w.viewport_ui_cb.as_ref().unwrap());
        let protected = egui::ViewportCommand::ContentProtected(true);
        assert!(!drawn && asked.contains(&protected));
        b.mouse_passthrough
    };
    sh.mark();
    assert_eq!(now(&sh), Some(true));
    sh.state().notice = None;
    missing(&h, &[Missing::Muted]);
    until(&mut h, "muted", |_| sh.state().reminder().is_some());
    assert_eq!(now(&sh), Some(false));
}

/// The system gives it to the window that is pressed, wherever that is.
#[test]
fn whatever_is_pressed_the_keyboard_goes_back() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = begin(&mut h, true, true, true);
    missing(&h, &[Missing::Muted]);
    tells(&mut h, Some(MUTED));
    // The words, and a button from which the hand goes away before it is up.
    let words = h.get_by_role(Role::Alert).rect().left_top() + vec2(60.0, 20.0);
    let button = h.get_by_label(FINE).rect().center();
    for (from, to) in [(words, words), (button, Pos2::ZERO)] {
        h.hover_at(from);
        h.drag_at(from);
        h.hover_at(to);
        h.event(egui::Event::PointerButton {
            pos: to,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        });
        h.step();
        assert!(sh.state().give_back && told(&h).is_some());
        h.run_steps(2);
    }
    // A sign that says its notice again, even when that has to wait for what passes.
    sh.mark();
    tells(&mut h, Some("Zoom marcado aqui"));
    h.get_by_label(MUTED).click();
    h.step();
    assert!(sh.state().give_back);
    // The same with the controls and the image of the person: until the next pass of the main window.
    for name in [
        "Pausar",
        "Continuar",
        "Zoom aqui",
        "Reiniciar",
        "Continuar gravando",
        "Mudar o tamanho",
    ] {
        h.run_steps(2);
        assert!(!sh.state().give_back, "{name}");
        // For a moment the recording may still say that it was paused.
        wait(&mut h, name, true);
        h.query_all_by_label(name).next().unwrap().click();
        h.step();
        assert!(sh.state().give_back, "{name}");
    }
}

#[test]
fn a_hand_from_outside_finds_the_button_that_closes_a_notice() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    begin(&mut h, true, true, true);
    for (what, words, button) in [
        (Missing::Dark, "A câmera está sem imagem", "Entendi"),
        (Missing::Muted, MUTED, FINE),
    ] {
        missing(&h, &[what]);
        tells(&mut h, Some(words));
        let rec = h.state().rec.as_ref().unwrap();
        // Both in the units of a desktop that shows everything once and a half as large.
        rec.shared.state().displays.iter_mut().for_each(|d| d.scale = 1.5);
        let k = place::units_of(1.5);
        let (all, at) = (rec.asking_at(&h.ctx).unwrap(), rec.fine_at(&h.ctx).unwrap());
        let inside = vec2(at.x - all.x, at.y - all.y) / k;
        let shown = h.get_by_role(Role::Alert).rect().min + inside;
        assert!(h.get_by_label(button).rect().contains(shown), "{words}");
    }
}

#[test]
fn the_notice_is_near_the_controls_and_over_nothing_of_ours() {
    let _turn = speak(Lang::PtBr);
    let h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, NONE);
    let sh = shared(&h);
    let mut s = sh.state();
    let mics = (0..6).map(|n| device(&n.to_string(), LONG, n == 0));
    (s.phase, s.mics) = (Phase::Recording, mics.collect());
    (s.parts.camera, s.parts.mic, s.devices.mic) = (true, true, Some("0".into()));
    s.status.missing = vec![Missing::Muted];
    let size = |s: &State| notice::Notice::now(s).unwrap().size(&h.ctx);
    s.reminders.choosing = true;
    let list = size(&s);
    s.reminders.choosing = false;
    let sizes = [vec2(300.0, 40.0), size(&s), list];
    for (w, tall, k) in [
        (1280.0, 720.0, 1.0),
        (1470.0, 956.0, 1.0),
        (1920.0, 1080.0, 1.5),
        (3840.0, 2160.0, 2.0),
    ] {
        let screen = Rect::new(-w, 100.0, w, tall);
        (s.on_display, s.scale) = (screen, k);
        s.displays = vec![display(1, "", screen, k)];
        let at = |(x, y): (usize, usize), w: f32, tall: f32| {
            let of = |n: usize, room: f32| room * n as f32 / 4.0;
            Rect::new(
                screen.x + of(x, screen.w - w),
                screen.y + of(y, screen.h - tall),
                w,
                tall,
            )
        };
        let places = || (0..25).map(|n| (n % 5, n / 5));
        for (bar, face) in places().flat_map(|a| places().map(move |b| (a, b))) {
            for side in [FaceSize::Small, FaceSize::Large].map(|f| f.points() * k) {
                s.bar.at = at(bar, bar::SIZE.x * k, bar::SIZE.y * k);
                s.face.at = s.beside_bar(at(face, side, side));
                let map = place::Map {
                    origin: takeo_core::geom::Vec2::new(screen.x, screen.y),
                    k,
                };
                let tools = overlay::tools_at(Some(map.local_rect(s.bar.at)), map.local_rect(screen));
                for (size, tools) in sizes
                    .iter()
                    .flat_map(|z| [None, Some(map.global_rect(tools))].map(|t| (*z, t)))
                {
                    let r = notice::position(&s, size, k, tools);
                    assert!((r.w, r.h) == (size.x * k, size.y * k));
                    let inside = r.x >= screen.x && r.y >= screen.y + notice::MENU * k;
                    assert!(inside && r.right() <= screen.right() && r.bottom() <= screen.bottom());
                    let ours = [Some(s.bar.at), tools, Some(s.face.at)];
                    let over = ours.map(|o| o.is_some_and(|o| place::overlaps(r, o)));
                    // With the tools there is no room for the whole list everywhere.
                    let full = tools.is_some() && size == list && tall / k <= 720.0;
                    let fine = over == [false; 3] || (full && over == [false, false, true]);
                    assert!(fine, "{r:?} over {ours:?} on {screen:?}: {over:?}");
                }
            }
        }
    }
}

#[test]
fn while_drawing_the_notice_is_in_the_drawing_and_is_pressed_there() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, SCREEN, 1.0, |ui, sh| {
        overlay::contents(ui, sh)
    });
    let sh = begin(&mut h, true, true, false);
    sh.toggle_pen();
    missing(&h, &[Missing::Muted, Missing::Playing]);
    tells(&mut h, Some(MUTED));
    assert!(!notice::wanted(&sh.state()), "not twice");
    // Neither its buttons nor its empty parts are paper.
    let empty = h.get_by_role(Role::Alert).rect().left_top() + vec2(12.0, 60.0);
    drag(&mut h, &[empty, empty + vec2(3.0, 5.0), empty + vec2(200.0, 0.0)]);
    click(&mut h, "Trocar de microfone");
    h.run_steps(3);
    click(&mut h, "Microfone do MacBook");
    tells(&mut h, Some(PLAYING));
    // The notice changes at once, and the recording takes the microphone when it can.
    let mic = Said::Added(Extra::Mic("mac".into()));
    until(&mut h, "added", |d| d.fake.said.lock().contains(&mic));
    assert_eq!(added(&h), [Extra::Mic("mac".into())]);
    click(&mut h, "Deixar assim");
    tells(&mut h, None);
    assert!(sh.state().pen.strokes().is_empty() && sh.state().pen.drawing);
    let ink = said(&h).iter().filter(|s| matches!(s, Said::Ink(_))).count();
    assert_eq!(ink, 0, "nothing of it in the video");
}

#[test]
fn a_press_on_the_notice_is_not_a_click_of_the_lesson() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = begin(&mut h, true, true, true);
    at(&mut h, 60);
    missing(&h, &[Missing::Dark]);
    tells(&mut h, Some(DARK));
    click(&mut h, "Entendi");
    let project = projects(&h).pop().unwrap();
    let file = project.join("take-1-telemetry.json");
    let click_at = |t: i64| format!(r#"{{"t":{t},"x":0.5,"y":0.5,"button":"left","up":{t}}}"#);
    let clicks = [30_000_000, 59_990_000].map(click_at).join(",");
    std::fs::write(&file, format!(r#"{{"clicks":[{clicks}]}}"#)).unwrap();
    h.state().fake.stop_fails.store(true, Relaxed);
    sh.stop();
    until(&mut h, "finished", |d| d.end.is_some());
    let left: takeo_core::telemetry::Telemetry =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(left.clicks.iter().map(|c| c.t).collect::<Vec<_>>(), [30_000_000]);
}

// ------------------------------------------------------------------------- pause, restart, the end

#[test]
fn a_pause_suspends_it_and_nothing_goes_from_one_take_to_the_next() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = begin(&mut h, true, true, true);
    missing(&h, &[Missing::NoVoice]);
    tells(&mut h, Some(NO_VOICE));
    sh.pause();
    tells(&mut h, None);
    stays_quiet(&mut h);
    sh.pause();
    tells(&mut h, Some(NO_VOICE));
    click(&mut h, FINE);
    stays_quiet(&mut h);
    // Starting over: what was missing is not there, and what was answered is asked again.
    click(&mut h, "Reiniciar");
    h.get_by_label("Recomeçar").click();
    starts(&mut h, 2);
    stays_quiet(&mut h);
    missing(&h, &[Missing::NoVoice]);
    tells(&mut h, Some(NO_VOICE));
    back(&mut h);
    let s = sh.state();
    assert!(s.reminder().is_none() && s.status.missing.is_empty());
}

#[test]
fn starting_over_keeps_what_came_on_in_the_middle() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = begin(&mut h, false, false, true);
    let waits = h.state().fake.add_waits.clone();
    click_first(&mut h, "Ligar o microfone");
    until(&mut h, "on", |_| sh.state().parts.mic);
    // This one is still on its way: it may be the one that does not turn on.
    waits.store(true, Relaxed);
    click_first(&mut h, "Ligar a câmera");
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
    tells(&mut h, Some(IMAGELESS));
}
/// Of two with the same words, the one on the controls.
fn click_first(h: &mut Harness<Desk>, what: &str) {
    h.query_all_by_label(what).next().unwrap().click();
    h.run_steps(2);
}

#[test]
fn the_end_tells_what_was_missing_for_most_of_the_take() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let mut note = |remind: bool, answer: Option<&str>, all: &[(i64, &[Missing])]| {
        shared(&h).state().prefs.remind = remind;
        h.state().fake.status.lock().mic_level = 0.2;
        let sh = begin(&mut h, true, true, false);
        // Who does not want to be told is not listened to for it either.
        assert_eq!(h.state().fake.minds.load(Relaxed), remind);
        for (t, what) in all {
            missing(&h, what);
            until(&mut h, "seen", |_| *sh.state().status.missing == **what);
            // From then until this moment.
            at(&mut h, *t);
        }
        if let Some(answer) = answer {
            h.run_steps(4);
            click(&mut h, answer);
        }
        sh.stop();
        until(&mut h, "finished", |d| d.end.is_some());
        let Some(Outcome::Finished { note, .. }) = h.state_mut().end.take() else {
            panic!("not finished")
        };
        let sh = reopen(&mut h, None);
        until(&mut h, "listed", |_| sh.state().listed);
        note
    };
    let playing = "O computador tocou som na maior parte da gravação, e ele ficou de fora.";
    let long: &[(i64, &[Missing])] = &[(10, &[]), (60, &[Missing::Playing])];
    assert_eq!(note(true, None, &[(10, &[]), (60, &[])]), None);
    assert_eq!(note(true, None, long).as_deref(), Some(playing));
    // For a while only, answered, or not wanted.
    let short: &[(i64, &[Missing])] = &[(10, &[Missing::Playing]), (60, &[])];
    assert_eq!(note(true, None, short), None);
    assert_eq!(note(true, Some("Deixar assim"), long), None);
    assert_eq!(note(false, None, long), None);
    // One after the other.
    let two: &[(i64, &[Missing])] = &[(10, &[]), (60, &[Missing::Muted, Missing::Dark])];
    assert_eq!(
        note(true, None, two).as_deref(),
        Some(
            "O microfone ficou mudo na maior parte da gravação. A câmera ficou sem imagem na maior parte da \
             gravação."
        )
    );
}

/// A microphone that gave no voice at all is told by the automatic edit, which always runs after a recording.
#[test]
fn the_end_does_not_repeat_what_the_automatic_edit_says() {
    let _turn = speak(Lang::PtBr);
    let h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, NONE);
    let sh = shared(&h);
    let status = |seconds: i64, mic_level: f32, missing: &[Missing]| RecordStatus {
        elapsed: seconds * 1_000_000,
        mic_level,
        missing: missing.to_vec(),
        ..Default::default()
    };
    let end = |all: &[RecordStatus]| {
        let mut lost = remind::Lost::default();
        all.iter().for_each(|s| lost.see(s));
        lost.most(&sh.state())
    };
    assert!(end(&[status(60, 0.0, &[Missing::Muted])]).is_empty());
    let noise = status(60, 0.001, &[Missing::NoVoice]);
    assert!(end(&[noise]).is_empty());
    let bump = [status(1, 0.4, &[]), status(60, 0.0, &[Missing::Muted])];
    assert!(end(&bump).is_empty());
    // It was heard, and then somebody muted it.
    let lesson = [status(20, 0.4, &[]), status(60, 0.0, &[Missing::Muted])];
    assert_eq!(end(&lesson).len(), 1);
}

#[test]
fn who_wants_no_reminders_still_has_the_signs() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    click(&mut h, "Opções e atalhos");
    click(&mut h, "Avisar quando algo ficar de fora");
    click(&mut h, "Voltar");
    assert!(!h.state().settings.record.remind);
    let sh = begin(&mut h, true, false, false);
    missing(&h, &[Missing::Muted, Missing::Playing]);
    until(&mut h, "missing", |_| sh.state().status.missing.len() == 2);
    stays_quiet(&mut h);
    h.get_by_label("Ligar a câmera");
    h.get_by_label("Gravar o som");
    // Pressing the sign asks for it.
    click(&mut h, MUTED);
    tells(&mut h, Some(MUTED));
}

// ------------------------------------------------------------------------------------ how it looks

/// Everything that is said while recording, on the smallest display, where the windows really are.
#[test]
fn every_notice_and_every_sign() {
    for (l, lang) in LANGS {
        let _turn = speak(lang);
        for ppp in [1.0, 2.0] {
            let fake = Fake {
                mics: Mutex::new(vec![
                    device("array", LONG, true),
                    device(
                        "headset",
                        "Headset sem fio da sala dos professores (USB 3.0)",
                        false,
                    ),
                    device("mac", "Microfone do MacBook", false),
                ]),
                ..small_display()
            };
            let mut h = desk(fake, lang, SMALL, ppp, PLACED);
            let shoot = |h: &mut Harness<Desk>, name: &str| {
                h.run_steps(3);
                let name = format!("notice-{name}-{l}-{ppp}");
                look(h, &name);
                whole(h, &name, &[]);
            };
            let words = |pt: &'static str, en: &'static str| if l == "pt" { pt } else { en };
            begin(&mut h, false, false, false);
            tells(
                &mut h,
                Some(words(
                    "Gravando sem a sua voz e",
                    "Recording without your voice and",
                )),
            );
            shoot(&mut h, "both");
            h.state().fake.add_waits.store(true, Relaxed);
            click_first(&mut h, words("Ligar o microfone", "Turn on the mic"));
            click_first(&mut h, words("Gravar o som", "Record the sound"));
            click_first(&mut h, words("Ligar a câmera", "Turn on the camera"));
            shoot(&mut h, "turning");
            h.state().fake.add_waits.store(false, Relaxed);
            back(&mut h);
            begin(&mut h, false, true, true);
            tells(&mut h, Some(words(VOICELESS, "Recording without your voice.")));
            shoot(&mut h, "voice");
            back(&mut h);
            begin(&mut h, true, false, true);
            tells(&mut h, Some(words(IMAGELESS, "Recording without your image.")));
            shoot(&mut h, "image");
            back(&mut h);
            let sh = begin(&mut h, true, true, false);
            for (what, name) in [
                (Missing::Playing, "playing"),
                (Missing::Dark, "dark"),
                (Missing::NoVoice, "no-voice"),
                (Missing::Muted, "muted"),
            ] {
                missing(&h, &[what]);
                until(&mut h, name, |_| sh.state().status.missing == [what]);
                shoot(&mut h, name);
            }
            // Its sign says what pressing it does, under the pointer.
            let muted = "The microphone is not picking anything up. It may be muted.";
            h.get_by_label(words(MUTED, muted)).hover();
            shoot(&mut h, "sign");
            click(&mut h, words("Trocar de microfone", "Change microphone"));
            shoot(&mut h, "microphones");
            let more = (1..=4).map(|n| device(&n.to_string(), &format!("Interface de {n} canais"), false));
            h.state().fake.mics.lock().extend(more);
            until(&mut h, "listed", |_| sh.state().mics.len() == 7);
            shoot(&mut h, "many-microphones");
            sh.toggle_pen();
            shoot(&mut h, "drawing");
            sh.toggle_pen();
            h.state().fake.mics.lock().truncate(1);
            until(&mut h, "listed", |_| sh.state().mics.len() == 1);
            sh.state().reminders.choosing = false;
            shoot(&mut h, "single");
        }
    }
}
