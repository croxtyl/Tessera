//! Tessera together with the real Element Desktop, on a homeserver of your own:
//! `ELEMENT_DESKTOP=…/element-desktop TESSERA_TEST_HS=http://127.0.0.1:18448 cargo test --test element -- --ignored`
//!
//! The server also has to be prepared as for `live.rs`. Element runs on a hidden
//! display with a profile that is thrown away.
mod common;
use common::{*, element::{Element, Report, see}};
use serde_json::json;
use tessera::backend::{account, compose, rooms};

fn root(name: &str) -> std::path::PathBuf { std::env::temp_dir().join(format!("tessera-with-element-{name}-{}", std::process::id())) }

/// An account for Element, which signs in with a password.
fn register(name: &str) -> String {
    let user = fresh(name);
    let url = format!("{}/_matrix/client/v3/register", std::env::var("TESSERA_TEST_HS").expect("TESSERA_TEST_HS"));
    let body = json!({ "username": user, "password": format!("test-pass-{user}"), "inhibit_login": true, "auth": { "type": "m.login.dummy" } });
    assert!(tokio::runtime::Runtime::new().unwrap().block_on(async { reqwest::Client::new().post(url).json(&body).send().await.unwrap().status() }).is_success());
    user
}

/// Tessera and Element in one encrypted room, which Tessera made.
fn together(root: &Path, direct: bool) -> (Backend, Element, String) {
    let element = Element::start(&register("eve"), false);
    let ann = sign_up(&root.join("a"), &fresh("ann"));
    if direct { ann.send(Command::StartDirect(element.user.clone())); }
    else { ann.send(Command::CreateRoom { name: "Pair".into(), topic: String::new(), encrypted: true, public: false, space: false, video: false }); }
    let room = wait(&ann, "the room", |s| s.rooms.iter().find(|r| r.id == s.timeline.room).map(|r| r.id.clone()));
    if !direct { ann.send(Command::Invite { room: room.clone(), user: element.user.clone() }); }
    element.join(&room);
    wait(&ann, "Element in the room", |s| s.members.iter().any(|m| m.user_id == element.user && !m.invited).then_some(()));
    (ann, element, room)
}

fn picture(path: &Path) { image::RgbImage::from_fn(320, 200, |x, _| if x < 160 { image::Rgb([250, 0, 0]) } else { image::Rgb([0, 0, 250]) }).save(path).unwrap(); }

#[test]
#[ignore = "needs a homeserver and Element"]
fn messages() {
    let root = root("messages");
    let (ann, el, room) = together(&root, false);
    let mut r = Report::default();
    let compose = |a: compose::Action| ann.send(Command::Compose { action: a, reply_to: None, thread: false });
    let in_room = |js: &str| js.replace("ROOM", &format!("{room:?}")).replace("ANN", &format!("{:?}", ann.state().me.user_id));
    // The id of what Element sent last with this text.
    let sent = |text: &str| el.until(text, &in_room(&format!("(()=>{{const e=T.event(ROOM,{text:?});return e&&!e.isSending()&&e.getId().startsWith('$')&&e.getId()}})()"))).as_str().unwrap().to_owned();

    r.step("text from Tessera, with formatting", || {
        say(&ann, "from **tessera**");
        el.until("bold text", "[...document.querySelectorAll('.mx_EventTile_body strong')].some(e=>e.textContent==='tessera')");
        assert_eq!(el.run(&in_room("T.events(ROOM).some(e=>e.isDecryptionFailure())")), false);
        assert_eq!(el.run(&in_room("T.events(ROOM).filter(e=>e.getType()==='m.room.message').every(e=>e.isEncrypted())")), true);
    });
    r.step("text typed in Element, with formatting", || {
        el.say("from **element** & `code`");
        see(&ann, "the text", |s| body(s, |m| matches!(&m.body, Body::Text { html: Some(h), .. } if h.contains("<strong>element</strong>") && h.contains("<code>code</code>")).then_some(())));
        see(&ann, "no warning", |s| body(s, |m| (m.sender == el.user && m.warning.is_none()).then_some(())));
    });
    r.step("list, quote, code block and spoiler from Tessera", || {
        compose(compose::Action::Formatted { plain: "secret".into(), html: Some("<ul><li>one</li></ul><blockquote>said</blockquote><pre><code class=\"language-rust\">let x = 1;</code></pre><span data-mx-spoiler>secret</span>".into()), emote: false });
        el.until("all of them", "!!document.querySelector('.mx_EventTile_body li') && !!document.querySelector('.mx_EventTile_body blockquote') && !!document.querySelector('.mx_EventTile_body pre code') && !!document.querySelector('.mx_EventTile_spoiler')");
    });
    r.step("emote both ways", || {
        compose(compose::Action::Formatted { plain: "waves".into(), html: None, emote: true });
        el.until("the emote", "T.tiles().some(e=>/\\*\\s+ann\\S*\\s+waves/.test(e.innerText))");
        el.say("/me nods");
        see(&ann, "the emote", |s| body(s, |m| matches!(&m.body, Body::Text { emote: true, plain, .. } if plain == "nods").then_some(())));
    });
    r.step("edit from Tessera", || {
        let id = say(&ann, "befroe");
        el.until("the first text", "T.shows('befroe')");
        ann.send(Command::Edit { event_id: id, text: "before".into(), thread: false });
        el.until("the new text", "T.tiles().some(e=>/before\\s*\\(edited\\)/.test(e.innerText))");
    });
    r.step("edit in Element, with the keyboard", || {
        el.say("tpyo");
        see(&ann, "the first text", |s| find(s, "tpyo").map(|_| ()));
        el.focus_composer();
        el.key("ArrowUp", 38);
        el.until("the edit box", "(()=>{const c=document.querySelector('.mx_EditMessageComposer .mx_BasicMessageComposer_input');if(!c)return false;c.focus();document.getSelection().selectAllChildren(c);return true})()");
        el.type_text("typo");
        el.key("Enter", 13);
        see(&ann, "the new text", |s| find(s, "typo").filter(|m| m.edited).map(|_| ()));
    });
    r.step("reactions both ways, and taking one back", || {
        let id = say(&ann, "react to this");
        el.until("the message", "T.shows('react to this')");
        ann.send(Command::React { event_id: id.clone(), key: "🎉".into(), thread: false });
        el.until("Tessera's reaction", "!!T.reaction('🎉')");
        el.run("T.reaction('🎉').click()");
        see(&ann, "both", |s| find(s, "react to this").filter(|m| m.reactions.iter().any(|x| x.key == "🎉" && x.count == 2 && x.mine)).map(|_| ()));
        ann.send(Command::React { event_id: id, key: "🎉".into(), thread: false });
        el.until("one left", "/🎉\\s*1/.test(T.reaction('🎉')?.innerText)");
    });
    r.step("replies both ways", || {
        el.say("a question");
        see(&ann, "the question", |s| find(s, "a question").map(|_| ()));
        let id = sent("a question");
        ann.send(Command::Send { text: "an answer".into(), reply_to: Some(id.clone()), thread: false });
        el.until("the answer with the question", "[...document.querySelectorAll('.mx_EventTile')].some(e=>e.querySelector('.mx_ReplyTile, .mx_ReplyChain')?.textContent.includes('a question') && e.textContent.includes('an answer'))");
        el.run(&in_room("mxDispatcher.dispatch({action:'reply_to_event',event:T.event(ROOM,'an answer'),context:'Room'})"));
        el.until("the reply box", "!!document.querySelector('.mx_ReplyPreview')");
        el.say("thanks");
        see(&ann, "the reply", |s| find(s, "thanks").filter(|m| m.reply.as_ref().is_some_and(|q| q.text.contains("an answer"))).map(|_| ()));
    });
    r.step("deleting both ways", || {
        let id = say(&ann, "oops from tessera");
        el.until("the message", "T.shows('oops from tessera')");
        ann.send(Command::Delete { event_id: id.clone(), thread: false });
        el.until("a deleted message", &in_room(&format!("T.room(ROOM).findEventById({id:?})?.isRedacted() && !T.shows('oops from tessera')")));
        el.say("oops from element");
        see(&ann, "the message", |s| find(s, "oops from element").map(|_| ()));
        let id = sent("oops from element");
        el.run(&in_room(&format!("T.cli.redactEvent(ROOM,{id:?}).then(()=>1)")));
        see(&ann, "a deleted message", |s| body(s, |m| (m.event_id.as_ref() == Some(&id) && m.body == Body::Redacted).then_some(())));
    });
    r.step("a thread, answered from both sides", || {
        let id = say(&ann, "start of a thread");
        ann.send(Command::OpenThread(id.clone()));
        see(&ann, "the thread", |s| s.thread.as_ref().filter(|t| !t.1.loading).map(|_| ()));
        ann.send(Command::Send { text: "first below".into(), reply_to: None, thread: true });
        el.until("its summary", "[...document.querySelectorAll('.mx_ThreadSummary')].some(e=>e.innerText.includes('first below'))");
        el.run("document.querySelector('.mx_ThreadSummary').click()");
        el.until("the thread's box", "(()=>{const c=document.querySelector('.mx_ThreadView .mx_BasicMessageComposer_input');if(!c)return false;c.focus();return document.activeElement===c})()");
        el.type_text("second below");
        el.key("Enter", 13);
        see(&ann, "Element's answer in the thread", |s| s.thread.as_ref()?.1.rows.iter().find_map(|x| matches!(x, Row::Message(m) if matches!(&m.body, Body::Text { plain, .. } if plain == "second below")).then_some(())));
        see(&ann, "two answers", |s| find(s, "start of a thread").filter(|m| m.thread_replies == 2).map(|_| ()));
        ann.send(Command::CloseThread);
        el.until("the thread closed", "document.querySelector('.mx_ThreadView') ? (T.press('Close', document.querySelector('.mx_RightPanel')), false) : true");
    });
    r.step("mentions both ways", || {
        // This is what picking someone from the suggestions writes.
        ann.send(Command::Send { text: format!("hello [Eve](https://matrix.to/#/{})", el.user), reply_to: None, thread: false });
        let id = see(&ann, "the mention", |s| find(s, "hello Eve").and_then(|m| m.event_id.clone()));
        el.until("a highlight", &in_room(&format!("!!T.tile({id:?})?.querySelector('.mx_UserPill') && T.cli.getPushActionsForEvent(T.room(ROOM).findEventById({id:?}))?.tweaks?.highlight")));
        el.focus_composer();
        let name = ann.state().me.user_id[1..].split(':').next().unwrap().to_owned();
        el.type_text(&format!("@{name}"));
        el.until("the suggestion", &format!("[...document.querySelectorAll('.mx_Autocomplete_Completion_pill, .mx_Autocomplete_Completion_block')].some(e=>e.textContent.includes({name:?}))"));
        el.key("Tab", 9);
        el.type_text("look");
        el.key("Enter", 13);
        see(&ann, "a highlighted mention", |s| body(s, |m| (m.sender == el.user && m.highlighted && matches!(&m.body, Body::Text { plain, .. } if plain.contains("look"))).then_some(())));
    });
    r.step("a poll from Tessera, voted on in Element", || {
        compose(compose::Action::Poll { question: "Beans?".into(), answers: vec!["Yes".into(), "No".into()], max: 1, secret: false });
        el.until("the poll", "(()=>{const o=[...document.querySelectorAll('.mx_PollOption')].find(e=>e.innerText.includes('Yes'));if(!o)return false;o.querySelector('input').click();return true})()");
        let poll = |s: &State| body(s, |m| if let Body::Poll(p) = &m.body && p.question == "Beans?" { Some((m.event_id.clone()?, p.clone())) } else { None });
        let (id, _) = see(&ann, "Element's vote", |s| poll(s).filter(|p| p.1.answers[0].votes == 1));
        ann.send(Command::Vote { event_id: id.clone(), answers: vec![poll(&ann.state()).unwrap().1.answers[1].id.clone()], thread: false });
        el.until("two votes", "/2 votes/.test(document.querySelector('.mx_MPollBody')?.innerText)");
        compose(compose::Action::EndPoll(id));
        el.until("the result", "/Final result/i.test(document.querySelector('.mx_MPollBody')?.innerText)");
    });
    r.step("a poll made in Element, voted on in Tessera", || {
        el.until("the menu", "T.press('More options', document.querySelector('.mx_MessageComposer'))");
        el.until("its entry", "T.press('Poll')");
        for (field, text) in [("#poll-topic-input", "Tea or coffee?"), ("#pollcreate_option_0", "Tea"), ("#pollcreate_option_1", "Coffee")] {
            el.until("the field", &format!("(()=>{{const i=document.querySelector({field:?});if(!i)return false;i.focus();return document.activeElement===i}})()"));
            el.type_text(text);
        }
        el.until("the button", "T.press('Create Poll', document.querySelector('.mx_Dialog'))");
        let poll = |s: &State| body(s, |m| if let Body::Poll(p) = &m.body && p.question == "Tea or coffee?" { Some((m.event_id.clone()?, p.clone())) } else { None });
        let (id, asked) = see(&ann, "the poll", poll);
        assert_eq!(asked.answers.iter().map(|a| a.text.as_str()).collect::<Vec<_>>(), ["Tea", "Coffee"]);
        ann.send(Command::Vote { event_id: id, answers: vec![asked.answers[0].id.clone()], thread: false });
        el.until("Tessera's vote", "[...document.querySelectorAll('.mx_MPollBody')].some(p=>p.innerText.includes('Tea') && /1 vote/.test(p.innerText))");
    });
    r.step("a picture from Tessera", || {
        let photo = root.join("photo.png");
        picture(&photo);
        compose(compose::Action::File { path: photo, caption: "Look".into(), clean: true });
        el.until("the picture and its caption", "T.tiles().some(e=>e.innerText.includes('Look') && [...e.querySelectorAll('img')].some(i=>i.complete&&i.naturalWidth>=100))");
    });
    r.step("a picture from Element", || {
        el.run(&in_room("(async()=>{const c=document.createElement('canvas');c.width=300;c.height=180;const g=c.getContext('2d');g.fillStyle='#0a0';g.fillRect(0,0,300,180);const b=await new Promise(r=>c.toBlob(r,'image/png'));window.sentBytes=b.size;await mxContentMessages.sendContentToRoom(new File([b],'green.png',{type:'image/png'}),ROOM,undefined,T.cli,undefined);return 1})()"));
        let media = see(&ann, "the picture", |s| body(s, |m| if let Body::Media { media, .. } = &m.body && media.kind == Attachment::Image && media.name == "green.png" { Some(media.clone()) } else { None }));
        assert_eq!((media.width, media.height), (300, 180));
        ann.send(Command::LoadPicture { source: media.source.clone(), size: 200 });
        see(&ann, "its pixels", |s| s.pictures.values().find_map(|p| if let Picture::Ready(f) = p && f.pixels[1] > 120 && f.pixels[0] < 60 { Some(()) } else { None }));
        let saved = root.join("green.png");
        ann.send(Command::Save { source: media.source, path: saved.clone() });
        see(&ann, "the file", |_| (std::fs::metadata(&saved).ok()?.len() == el.run("window.sentBytes").as_u64()?).then_some(()));
    });
    r.step("a voice message from Tessera", || {
        let sound = root.join("voice.ogg");
        assert!(std::process::Command::new("ffmpeg").args(["-loglevel", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=3", "-c:a", "libopus"]).arg(&sound).status().unwrap().success());
        compose(compose::Action::Voice { path: sound, length_ms: 3000, levels: vec![0.2, 0.9, 0.4] });
        el.until("a playable voice message", "/0:03/.test(T.voice()?.innerText)");
        el.until("the play button", "(()=>{const b=T.voice()?.querySelector('.mx_PlayPauseButton');if(!b||b.disabled||b.getAttribute('aria-disabled')==='true')return false;b.click();return true})()");
        el.until("it playing", "(()=>{const b=T.voice()?.querySelector('.mx_PlayPauseButton');return b?.getAttribute('aria-label')==='Pause'})()");
    });
    r.step("a voice message recorded in Element", || {
        el.until("the record button", "T.press(/^Voice Message$/i) || (T.press('More options', document.querySelector('.mx_MessageComposer')), false)");
        std::thread::sleep(Duration::from_secs(2));
        el.until("the send button", "T.press(/^Send voice message$|^Send message$/i)");
        let media = see(&ann, "the voice message", |s| body(s, |m| if let Body::Media { media, .. } = &m.body && media.kind == Attachment::Voice && m.sender == el.user { Some(media.clone()) } else { None }));
        assert!(media.duration_ms > 1000 && media.waveform.len() > 5, "{media:?}");
        ann.send(Command::Play(media.clone()));
        see(&ann, "it playing", |s| s.playback.as_ref().filter(|p| p.source == media.source && p.at_ms > 300).map(|_| ()));
        ann.send(Command::Playing(tessera::backend::Order::Stop));
    });
    r.step("a video and a file from Tessera", || {
        let (video, file) = (root.join("clip.mp4"), root.join("notes.txt"));
        assert!(std::process::Command::new("ffmpeg").args(["-loglevel", "error", "-f", "lavfi", "-i", "testsrc=size=320x180:rate=25:duration=2", "-pix_fmt", "yuv420p"]).arg(&video).status().unwrap().success());
        std::fs::write(&file, "some notes").unwrap();
        compose(compose::Action::File { path: video, caption: String::new(), clean: true });
        el.until("the video", "(()=>{const v=T.tiles().map(e=>e.querySelector('video')).find(Boolean);if(!v)return false;if(v.videoWidth)return v.videoWidth===320;v.muted=true;v.play().catch(()=>0);return false})()");
        compose(compose::Action::File { path: file, caption: String::new(), clean: true });
        el.until("the file", "T.tiles().some(e=>(e.innerText+[...e.querySelectorAll('[aria-label],[title]')].map(x=>x.getAttribute('aria-label')+x.title).join()).includes('notes.txt'))");
    });
    r.step("places both ways", || {
        compose(compose::Action::Location { lat: 52.2297, lon: 21.0122, label: "Here".into() });
        el.until("the place", &in_room("T.events(ROOM).some(e=>e.getContent().msgtype==='m.location' && e.getContent()['org.matrix.msc3488.location']?.uri?.startsWith('geo:52.2297')) && !!document.querySelector('.mx_MLocationBody')"));
        el.run(&in_room("T.cli.sendMessage(ROOM,{msgtype:'m.location',body:'There',geo_uri:'geo:48.85,2.35;u=10','org.matrix.msc3488.location':{uri:'geo:48.85,2.35;u=10',description:null},'org.matrix.msc3488.asset':{type:'m.self'},'org.matrix.msc3488.ts':Date.now(),'org.matrix.msc1767.text':'There'}).then(()=>1)"));
        see(&ann, "the place", |s| body(s, |m| matches!(&m.body, Body::Location { geo, .. } if geo.starts_with("geo:48.85")).then_some(())));
    });
    r.step("a sticker from Element", || {
        el.run(&in_room("(async()=>{const c=document.createElement('canvas');c.width=c.height=64;const b=await new Promise(r=>c.toBlob(r,'image/png'));const u=await T.cli.uploadContent(b);await T.cli.sendStickerMessage(ROOM,u.content_uri,{w:64,h:64,mimetype:'image/png',size:b.size},'A cat');return 1})()"));
        see(&ann, "the sticker", |s| body(s, |m| matches!(&m.body, Body::Media { media, .. } if m.sender == el.user && media.name == "A cat").then_some(())));
    });
    r.step("pinned messages both ways", || {
        let id = say(&ann, "pin me");
        ann.send(Command::Room { room: room.clone(), action: rooms::Action::UserLevel { user: el.user.clone(), value: 50 } });
        el.until("the right to pin", &in_room("T.room(ROOM).currentState.maySendStateEvent('m.room.pinned_events',T.cli.getUserId())"));
        ann.send(Command::Pin { event_id: id.clone(), pinned: true });
        el.until("the banner", "document.querySelector('.mx_PinnedMessageBanner')?.innerText.includes('pin me')");
        let other = sent("a question");
        el.run(&in_room(&format!("T.cli.sendStateEvent(ROOM,'m.room.pinned_events',{{pinned:[{id:?},{other:?}]}},'').then(()=>1)")));
        see(&ann, "both", |s| s.rooms.iter().any(|x| x.id == room && x.pinned == [id.clone(), other.clone()]).then_some(()));
    });
    r.step("typing notices both ways", || {
        ann.send(Command::Typing(true));
        el.until("the notice", "!!document.querySelector('.mx_WhoIsTypingTile')?.innerText.includes('typing')");
        ann.send(Command::Typing(false));
        el.focus_composer();
        el.type_text("not sent");
        see(&ann, "Element typing", |s| (!s.timeline.typing.is_empty()).then_some(()));
        el.run("(()=>{const c=document.querySelector('.mx_BasicMessageComposer_input');c.focus();document.getSelection().selectAllChildren(c);return true})()");
        el.key("Backspace", 8);
    });
    r.step("read receipts both ways", || {
        let id = say(&ann, "did you read this");
        el.until("the message", "T.shows('did you read this')");
        el.focus_composer();
        see(&ann, "Element's receipt", |s| find(s, "did you read this").filter(|m| m.read_by.contains(&el.user)).map(|_| ()));
        el.say("and this");
        see(&ann, "the message", |s| find(s, "and this").map(|_| ()));
        ann.send(Command::MarkRead { thread: false });
        let last = sent("and this");
        el.until("Tessera's receipt", &in_room(&format!("T.room(ROOM).hasUserReadEvent(ANN,{last:?})")));
        assert_ne!(id, last);
    });
    r.step("nothing left unreadable or in trouble", || {
        assert_eq!(el.run(&in_room("T.events(ROOM).filter(e=>e.isDecryptionFailure()||e.status==='not_sent').map(e=>e.getId())")), json!([]));
        assert!(body(&ann.state(), |m| (m.body == Body::Undecryptable || m.delivery == Delivery::Failed).then_some(())).is_none());
        assert!(el.run("T.tiles().length").as_u64().is_some_and(|n| n > 3), "no messages were found to look at");
        assert_eq!(el.run("T.tiles().filter(e=>/could not (render|load)|Unable to decrypt|Can.t load this message/i.test(e.innerText)).map(e=>e.innerText.slice(0,200))"), json!([]));
        no_errors(&[&ann]);
    });
    el.shot("element-messages");
    r.end();
    let _ = std::fs::remove_dir_all(root);
}

/// The emoji both sides show while they compare.
fn emoji(s: &State) -> Option<Vec<String>> { s.verify.as_ref().and_then(|v| if let Stage::Compare(e) = &v.stage { Some(e.iter().map(|e| e.0.clone()).collect()) } else { None }) }

/// Element's half of a verification; it starts with the first request that comes in.
const VERIFY: &str = "(()=>{window.V={};const go=async q=>{V.request=q;const start=v=>{if(V.verifier)return;V.verifier=v;const show=c=>{V.sas=c;V.emoji=c.sas.emoji.map(e=>e[0])};const c=v.getShowSasCallbacks();if(c)show(c);v.on('show_sas',show);v.verify().then(()=>V.done=true,e=>V.error=String(e))};
    q.on('change',()=>{if(q.verifier)start(q.verifier)});if(!q.initiatedByMe)await q.accept();if(q.verifier)start(q.verifier)};V.go=go;T.cli.on('crypto.verificationRequestReceived',go);return true})()";

fn compare(el: &Element, who: &Backend) {
    let theirs = el.until("emoji", "window.V.emoji");
    let ours = see(who, "emoji", emoji);
    assert_eq!(theirs, json!(ours), "different emoji");
    assert_eq!(ours.len(), 7);
    who.send(Command::CompareResult(true));
    el.run("V.sas.confirm().then(()=>1)");
    el.until("the end of the verification", "V.error ? 'failed: ' + V.error : V.done && 'done'");
    assert_eq!(el.run("V.error ?? 'none'"), "none");
}

fn trusts(el: &Element, user: &str, device: &str) { el.until("trust", &format!("T.crypto.getDeviceVerificationStatus({user:?},{device:?}).then(s=>s?.crossSigningVerified)")); }

#[test]
#[ignore = "needs a homeserver and Element"]
fn trust_and_keys() {
    let root = root("trust");
    let mut r = Report::default();
    r.step("another person verified from Tessera, by emoji", || {
        let (ann, el, room) = together(&root.join("person"), true);
        el.run(VERIFY);
        ann.send(Command::Verify(Some(el.user.clone())));
        compare(&el, &ann);
        let me = ann.state().me.user_id.clone();
        el.until("ann trusted", &format!("T.crypto.getUserVerificationStatus({me:?}).then(s=>s.isCrossSigningVerified())"));
        see(&ann, "the end", |s| s.verify.as_ref().filter(|v| v.stage == Stage::Done).map(|_| ()));
        let _ = room;
        no_errors(&[&ann]);
    });
    r.step("another person verified from Element, by emoji", || {
        let (ann, el, room) = together(&root.join("person2"), true);
        el.run(VERIFY);
        let me = ann.state().me.user_id.clone();
        el.run(&format!("T.crypto.requestVerificationDM({me:?},{room:?}).then(q=>V.go(q)).then(()=>1)"));
        see(&ann, "the request", |s| s.verify.as_ref().filter(|v| v.stage == Stage::Asked && v.who == el.user).map(|_| ()));
        ann.send(Command::AcceptVerification);
        el.until("it accepted", "V.request.phase >= 3");
        if emoji(&ann.state()).is_none() { el.run("(async()=>{if(!V.request.verifier){await V.request.startVerification('m.sas.v1')}return 1})()"); }
        compare(&el, &ann);
        el.until("ann trusted", &format!("T.crypto.getUserVerificationStatus({me:?}).then(s=>s.isCrossSigningVerified())"));
        no_errors(&[&ann]);
    });
    r.step("a Tessera session verified by the account's Element", || {
        let user = register("zoe");
        let el = Element::start(&user, false);
        el.until("Element trusting itself", "T.crypto.isCrossSigningReady()");
        el.run(VERIFY);
        let zoe = sign_in(&root.join("zoe"), &user);
        assert!(!zoe.state().verified);
        zoe.send(Command::Verify(None));
        compare(&el, &zoe);
        see(&zoe, "trust", |s| s.verified.then_some(()));
        let me = zoe.state().me.clone();
        trusts(&el, &me.user_id, &me.device_id);
        zoe.send(Command::Account(account::Action::LoadDevices));
        see(&zoe, "Element trusted in the list of sessions", |s| s.devices.iter().find(|d| d.id == el.device && d.verified).map(|_| ()));
        zoe.send(Command::CloseVerification);
        // What one session sends, the other can read, and settings follow.
        zoe.send(Command::CreateRoom { name: "Shared".into(), topic: String::new(), encrypted: true, public: false, space: false, video: false });
        let room = see(&zoe, "the room", |s| s.rooms.iter().find(|x| x.name == "Shared" && x.id == s.timeline.room).map(|x| x.id.clone()));
        el.open_room(&room);
        say(&zoe, "to my other session");
        el.until("the text", "T.shows('to my other session')");
        el.say("and back");
        see(&zoe, "the text", |s| find(s, "and back").filter(|m| m.mine).map(|_| ()));
        zoe.send(Command::Favourite { room: room.clone(), on: true });
        el.until("a favourite", &format!("!!T.room({room:?}).tags['m.favourite']"));
        el.run(&format!("T.cli.deleteRoomTag({room:?},'m.favourite').then(()=>T.cli.setRoomTag({room:?},'m.lowpriority',{{order:0.5}})).then(()=>1)"));
        see(&zoe, "low priority", |s| s.rooms.iter().any(|x| x.id == room && x.low_priority && !x.favourite).then_some(()));
        zoe.send(Command::Account(account::Action::Ignore { user: "@spam:tessera.test".into(), on: true }));
        el.until("the ignored person", "T.cli.getIgnoredUsers().includes('@spam:tessera.test')");
        zoe.send(Command::SetNotify { room: room.clone(), level: Some(Notify::Nothing) });
        el.until("a muted room", &format!("T.cli.pushRules.global.override.concat(T.cli.pushRules.global.room??[]).some(x=>x.enabled&&(x.rule_id==={room:?}||x.conditions?.some(c=>c.pattern==={room:?})))"));
        no_errors(&[&zoe]);
    });
    r.step("Element recovered with a key made by Tessera, with old messages", || {
        let user = fresh("kim");
        let kim = sign_up(&root.join("kim"), &user);
        kim.send(Command::CreateRecoveryKey);
        let key = see(&kim, "a recovery key", |s| s.new_recovery_key.clone());
        see(&kim, "recovery", |s| (s.recovery == Recovery::Enabled).then_some(()));
        kim.send(Command::CreateRoom { name: "Diary".into(), topic: String::new(), encrypted: true, public: false, space: false, video: false });
        let room = see(&kim, "the room", |s| s.rooms.iter().find(|x| x.name == "Diary" && x.id == s.timeline.room).map(|x| x.id.clone()));
        say(&kim, "written long ago");
        std::thread::sleep(Duration::from_secs(3));
        let el = Element::start(&user, true);
        el.until("the question for the key", "(()=>{if(document.querySelector('.mx_AccessSecretStorageDialog, #mx_securityKey, [name=securityKey], input[id*=ecurity]'))return true;T.press(/recovery key/i);return false})()");
        el.until("its field", "(()=>{const i=document.querySelector('#mx_securityKey, [name=securityKey], .mx_AccessSecretStorageDialog input, .mx_AccessSecretStorageDialog textarea');if(!i)return false;i.focus();return document.activeElement===i})()");
        el.type_text(&key);
        el.until("the button", "T.press(/^(Continue|Verify)$/)");
        trusts(&el, &el.user, &el.device);
        el.until("the end of the dialogs", "(()=>{if(document.querySelector('.mx_RoomView, .mx_HomePage, .mx_LeftPanel, nav'))return true;T.press(/^(Done|Continue)$/);return false})()");
        el.open_room(&room);
        el.until("the old text", "T.shows('written long ago')");
        kim.send(Command::Account(account::Action::LoadDevices));
        see(&kim, "Element trusted by Tessera", |s| { s.devices.iter().find(|d| d.id == el.device && d.verified).map(|_| ()) });
    });
    r.step("Tessera recovered with a key made by Element, with old messages", || {
        let user = register("lea");
        let el = Element::start(&user, false);
        el.until("Element trusting itself", "T.crypto.isCrossSigningReady()");
        let key = el.run("(async()=>{const k=await T.crypto.createRecoveryKeyFromPassphrase();T.saving=T.crypto.bootstrapSecretStorage({createSecretStorageKey:async()=>k,setupNewSecretStorage:true,setupNewKeyBackup:true}).then(()=>T.saved=true,e=>T.saved=String(e));return k.encodedPrivateKey})()").as_str().unwrap().to_owned();
        // It asks for the key once for each thing it stores.
        for _ in 0..40 {
            if el.run("!!T.saved") == json!(true) { break; }
            if el.run("(()=>{const i=document.querySelector('.mx_Dialog input, .mx_AccessSecretStorageDialog input');if(!i||i.value)return false;i.focus();return document.activeElement===i})()") == json!(true) {
                el.type_text(&key);
                el.until("the button", "!!T.saved || T.press('Continue', document.querySelector('.mx_Dialog'))");
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        assert_eq!(el.until("the key saved", "T.saved"), json!(true));
        el.until("a running backup", "T.crypto.getActiveSessionBackupVersion()");
        let room = el.run("T.cli.createRoom({name:'Old',initial_state:[{type:'m.room.encryption',state_key:'',content:{algorithm:'m.megolm.v1.aes-sha2'}}]}).then(r=>r.room_id)").as_str().unwrap().to_owned();
        el.open_room(&room);
        el.until("encryption", &format!("T.room({room:?}).hasEncryptionStateEvent()"));
        el.say("from before");
        el.until("the text", "T.shows('from before')");
        std::thread::sleep(Duration::from_secs(12));
        let lea = sign_in(&root.join("lea"), &user);
        lea.send(Command::Recover(key));
        see(&lea, "trust", |s| s.verified.then_some(()));
        lea.send(Command::OpenRoom(room));
        see(&lea, "the old text", |s| find(s, "from before").map(|_| ()));
        no_errors(&[&lea]);
    });
    r.end();
    let _ = std::fs::remove_dir_all(root);
}

fn person(s: &State, who: &str, check: impl Fn(&Caller) -> bool) -> Option<()> { s.call.as_ref()?.people.iter().find(|p| p.user_id == who && check(p)).map(|_| ()) }
/// Element's test camera is mostly green.
fn green(p: &Caller) -> bool { p.video.as_ref().is_some_and(|f| f.width > 100 && f.pixels.as_chunks::<4>().0.iter().filter(|c| c[1] > 120 && c[0] < 110 && c[2] < 110).count() * 5 > (f.width * f.height) as usize) }

#[test]
#[ignore = "needs a homeserver and Element"]
fn direct_calls() {
    let root = root("direct");
    let (ann, el, room) = together(&root, true);
    let me = ann.state().me.user_id.clone();
    el.run(&format!("Object.defineProperty(T,'phone',{{get:()=>mxSdkContext.legacyCallHandler}});Object.defineProperty(T,'talk',{{get:()=>T.phone.getCallForRoom({room:?})}});1"));
    let quiet = || { see(&ann, "no call", |s| (s.call.is_none() && s.ringing.is_none()).then_some(())); el.until("no call", "!T.talk || T.talk.state==='ended'"); };
    let mut r = Report::default();
    r.step("video call from Tessera, answered in Element with its button", || {
        ann.send(Command::StartDirectCall { room: room.clone(), video: true });
        el.until("it ringing", "T.talk?.state==='ringing' && T.talk.type==='video'");
        el.until("the button to answer", "T.press(/^(Accept|Answer|Join|Video call)$/i, document.querySelector('.mx_ToastContainer') ?? document.body)");
        el.until("the connection", "T.talk?.state==='connected'");
        see(&ann, "the connection", |s| s.call.as_ref().filter(|c| c.direct && c.connected).map(|_| ()));
    });
    r.step("its sound and pictures, both ways", || {
        see(&ann, "Element's sound", |s| person(s, &el.user, |p| p.heard));
        see(&ann, "Element's picture", |s| person(s, &el.user, green));
        el.until("Tessera's picture", "[...document.querySelectorAll('video')].some(v=>T.ours(v))");
        el.until("Tessera's sound", "(async()=>{const p=T.talk.peerConn;const l=()=>p.getStats().then(s=>[...s.values()].find(x=>x.type==='inbound-rtp'&&x.kind==='audio'));const x=await l();return x&&x.audioLevel>0.05&&x.packetsReceived>20})()");
    });
    r.step("mute and camera, both ways", || {
        ann.send(Command::MuteMicrophone(true));
        el.until("Tessera muted", "T.talk.remoteUsermediaFeed.isAudioMuted()");
        ann.send(Command::Camera(false));
        el.until("Tessera's camera off", "T.talk.remoteUsermediaFeed.isVideoMuted()");
        ann.send(Command::MuteMicrophone(false));
        el.until("Tessera audible", "!T.talk.remoteUsermediaFeed.isAudioMuted()");
        el.run("T.talk.setMicrophoneMuted(true).then(()=>1)");
        see(&ann, "Element muted", |s| person(s, &el.user, |p| p.muted));
        el.run("T.talk.setLocalVideoMuted(true).then(()=>1)");
        see(&ann, "Element's camera off", |s| person(s, &el.user, |p| p.video.is_none()));
        el.run("T.talk.setLocalVideoMuted(false).then(()=>T.talk.setMicrophoneMuted(false)).then(()=>1)");
        see(&ann, "Element back", |s| person(s, &el.user, |p| !p.muted && green(p)));
        ann.send(Command::Camera(true));
        el.until("Tessera's picture again", "[...document.querySelectorAll('video')].some(v=>T.ours(v))");
    });
    r.step("held by Element and taken up again", || {
        el.run("T.talk.setRemoteOnHold(true); 1");
        std::thread::sleep(Duration::from_secs(3));
        assert!(ann.state().call.is_some(), "the call ended");
        el.run("T.talk.setRemoteOnHold(false); 1");
        std::thread::sleep(Duration::from_secs(1));
        el.until("the picture after it", "[...document.querySelectorAll('video')].some(v=>T.ours(v))");
        see(&ann, "sound after it", |s| person(s, &el.user, |p| p.heard && p.connected));
    });
    r.step("ended by Tessera", || { ann.send(Command::LeaveCall); quiet(); });
    r.step("video call from Element, ended by Element", || {
        el.run(&format!("T.phone.placeCall({room:?},'video').then(()=>1)"));
        let ring = see(&ann, "the ring", |s| s.ringing.clone());
        assert!(ring.direct && ring.video && el.user.contains(&ring.caller), "{ring:?}");
        ann.send(Command::AnswerDirectCall);
        el.until("the connection", "T.talk?.state==='connected'");
        see(&ann, "Element's picture", |s| person(s, &el.user, green));
        see(&ann, "Element's sound", |s| person(s, &el.user, |p| p.heard));
        el.until("Tessera's picture", "[...document.querySelectorAll('video')].some(v=>T.ours(v))");
        el.run(&format!("T.phone.hangupOrReject({room:?}); 1"));
        quiet();
    });
    r.step("voice call from Element", || {
        el.run(&format!("T.phone.placeCall({room:?},'voice').then(()=>1)"));
        assert!(!see(&ann, "the ring", |s| s.ringing.clone()).video);
        ann.send(Command::AnswerDirectCall);
        el.until("the connection", "T.talk?.state==='connected'");
        see(&ann, "Element's sound", |s| person(s, &el.user, |p| p.heard));
        ann.send(Command::LeaveCall);
        quiet();
    });
    r.step("turned down by each side", || {
        ann.send(Command::StartDirectCall { room: room.clone(), video: false });
        el.until("it ringing", "T.talk?.state==='ringing'");
        el.run(&format!("T.phone.hangupOrReject({room:?},true); 1"));
        see(&ann, "the refusal", |s| s.error.clone().filter(|e| e.contains("declined") && s.call.is_none()));
        ann.send(Command::ClearError);
        quiet();
        el.run(&format!("T.phone.placeCall({room:?},'voice').then(()=>1)"));
        see(&ann, "the ring", |s| s.ringing.clone());
        ann.send(Command::DeclineCall);
        el.until("the refusal", "!T.talk || T.talk.state==='ended'");
        quiet();
    });
    r.step("given up before an answer, by each side", || {
        ann.send(Command::StartDirectCall { room: room.clone(), video: false });
        el.until("it ringing", "T.talk?.state==='ringing'");
        ann.send(Command::LeaveCall);
        quiet();
        el.run(&format!("T.phone.placeCall({room:?},'voice').then(()=>1)"));
        see(&ann, "the ring", |s| s.ringing.clone());
        el.run(&format!("T.phone.hangupOrReject({room:?}); 1"));
        quiet();
    });
    r.step("no errors", || { assert_ne!(me, el.user); no_errors(&[&ann]); });
    r.end();
    let _ = std::fs::remove_dir_all(root);
}

/// Whether Tessera and Element each announce themselves the newer way.
fn group_call(new: bool, element_new: bool) {
    let root = root(&format!("group-{new}-{element_new}"));
    let (ann, el, room) = together(&root, false);
    let me = ann.state().me.user_id.clone();
    ann.send(Command::AllowCalls(room.clone()));
    let mut settings = ann.state().settings.clone();
    settings.new_calls = new;
    ann.send(Command::Configure(settings));
    el.run(&format!("localStorage.setItem('matrix-setting-matrix-rtc-mode',JSON.stringify({:?})); 1", if element_new { "matrix_2_0" } else { "compatibility" }));
    let open = || {
        el.run(&format!("mxDispatcher.dispatch({{action:'view_room',room_id:{room:?},view_call:true,metricsTrigger:undefined}}); 1"));
        el.call("the call joined", "(()=>{const b=document.querySelector('[data-testid=lobby_joinCall]');if(b&&!b.disabled){b.click();return false}return !!document.querySelector('[data-testid=incall_leave]')})()");
    };
    let mut r = Report::default();
    r.step("Element joining Tessera's call", || {
        ann.send(Command::StartCall { room: room.clone(), video: true });
        see(&ann, "the call", |s| s.call.as_ref().filter(|c| c.connected && c.encrypted).map(|_| ()));
        ann.send(Command::Camera(true));
        open();
        see(&ann, "Element in the call", |s| person(s, &el.user, |p| p.connected));
        assert_eq!(ann.state().call.as_ref().unwrap().people.len(), 2, "{:?}", ann.state().call);
    });
    r.step("encrypted sound and pictures, both ways", || {
        see(&ann, "Element's sound", |s| person(s, &el.user, |p| p.heard && !p.locked));
        see(&ann, "Element's picture", |s| person(s, &el.user, |p| green(p) && !p.locked));
        el.call("Tessera's picture", "[...document.querySelectorAll('video')].some(v=>T.ours(v))");
        el.call("Tessera's sound", "(async()=>{const a=[...document.querySelectorAll('audio')].find(a=>a.srcObject?.getAudioTracks().length);if(!a)return false;const c=window.earCtx??=new AudioContext();await c.resume();const n=c.createAnalyser();c.createMediaStreamSource(a.srcObject).connect(n);await new Promise(r=>setTimeout(r,400));const d=new Float32Array(n.fftSize);n.getFloatTimeDomainData(d);return Math.max(...d)>0.02})()");
    });
    r.step("raised hands both ways", || {
        ann.send(Command::RaiseHand(true));
        el.call("Tessera's hand", "document.body.innerText.includes('✋') || !!document.querySelector('[class*=raisedHand],[class*=RaisedHand],[class*=handRaised]')");
        el.shot(if new { "group-new-hand" } else { "group-hand" });
        ann.send(Command::RaiseHand(false));
        el.call("Tessera's hand down", "!document.body.innerText.includes('✋') && !document.querySelector('[class*=raisedHand],[class*=RaisedHand],[class*=handRaised]')");
        el.call("the reactions menu", "T.press(/reactions/i)");
        el.call("the hand button", "T.press(/raise hand/i)");
        see(&ann, "Element's hand", |s| person(s, &el.user, |p| p.hand));
        el.call("the hand down", "T.press(/lower hand/i) || (T.press(/reactions/i), false)");
        see(&ann, "Element's hand down", |s| person(s, &el.user, |p| !p.hand));
    });
    r.step("reactions both ways", || {
        ann.send(Command::CallReaction("🎉".into()));
        el.call("Tessera's reaction", "document.body.innerText.includes('🎉')");
        el.call("Element's reaction", "(()=>{const b=[...document.querySelectorAll('button')].find(b=>b.innerText.trim()==='👍'&&T.seen(b));if(b){b.click();return true}T.press(/reactions/i);return false})()");
        see(&ann, "Element's reaction", |s| person(s, &el.user, |p| p.reaction.as_deref() == Some("👍")));
    });
    r.step("mute and camera, both ways", || {
        ann.send(Command::Camera(false));
        el.call("Tessera's camera off", "![...document.querySelectorAll('video')].some(v=>T.seen(v)&&!v.paused&&v.srcObject?.getVideoTracks().some(t=>!t.muted&&t.readyState==='live')&&T.ours(v))");
        ann.send(Command::Camera(true));
        el.call("Tessera's picture again", "[...document.querySelectorAll('video')].some(v=>T.ours(v))");
        el.call("the microphone button", "T.press(/^mute microphone$/i)");
        see(&ann, "Element muted", |s| person(s, &el.user, |p| p.muted));
        el.call("the microphone button", "T.press(/^unmute microphone$/i)");
        see(&ann, "Element audible", |s| person(s, &el.user, |p| !p.muted));
        el.call("the camera button", "T.press(/^stop video$/i)");
        see(&ann, "Element's camera off", |s| person(s, &el.user, |p| p.video.is_none()));
        el.call("the camera button", "T.press(/^start video$/i)");
        see(&ann, "Element's picture again", |s| person(s, &el.user, green));
    });
    r.step("Tessera's screen in Element", || {
        ann.send(Command::Camera(false));
        ann.send(Command::ShareScreen(true));
        el.call("the screen", "[...document.querySelectorAll('video')].some(v=>T.ours(v))");
        ann.send(Command::ShareScreen(false));
        ann.send(Command::Camera(true));
    });
    r.step("Element's screen in Tessera", || {
        el.call("the button", "(()=>{const b=document.querySelector('[data-testid=incall_screenshare]');if(!b)return false;b.click();return true})()");
        see(&ann, "the screen", |s| person(s, &el.user, |p| p.screen.as_ref().is_some_and(|f| f.width > 100)));
        for hidden in [true, false] {
            ann.send(Command::HideScreen { user: el.user.clone(), device: el.device.clone(), on: hidden });
            see(&ann, "the screen hidden or back", |s| person(s, &el.user, |p| p.hidden == hidden && p.screen.is_none() == hidden));
        }
        el.call("the button", "(()=>{document.querySelector('[data-testid=incall_screenshare]').click();return true})()");
        see(&ann, "the end of it", |s| person(s, &el.user, |p| p.screen.is_none()));
    });
    r.step("Tessera leaving and coming back", || {
        ann.send(Command::LeaveCall);
        see(&ann, "the end", |s| s.call.is_none().then_some(()));
        see(&ann, "Element alone in the call", |s| s.rooms.iter().any(|x| x.id == room && x.in_call == [el.user.clone()]).then_some(()));
        el.call("one person", "document.querySelectorAll('[data-testid=videoTile]').length===1");
        ann.send(Command::StartCall { room: room.clone(), video: false });
        see(&ann, "Element's sound", |s| person(s, &el.user, |p| p.heard && !p.locked));
        el.call("two people", "document.querySelectorAll('[data-testid=videoTile]').length>=2");
    });
    r.step("Element leaving", || {
        el.call("the button", "(()=>{document.querySelector('[data-testid=incall_leave]').click();return true})()");
        see(&ann, "nobody else", |s| s.call.as_ref().filter(|c| c.people.len() == 1).map(|_| ()));
        ann.send(Command::LeaveCall);
        see(&ann, "an empty call", |s| s.rooms.iter().any(|x| x.id == room && x.in_call.is_empty()).then_some(()));
        el.until("an empty call in Element", &format!("(()=>{{const m=T.room({room:?}).currentState.getStateEvents('org.matrix.msc3401.call.member');return !m.some(e=>e.getContent().application)}})()"));
    });
    r.step("no errors", || { assert_ne!(me, el.user); no_errors(&[&ann]); });
    r.end();
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "needs a homeserver, a MatrixRTC service and Element"]
fn group_calls() { group_call(false, false); }

#[test]
#[ignore = "needs a homeserver, a MatrixRTC service and Element"]
fn newer_group_calls() { group_call(true, true); }

#[test]
#[ignore = "needs a homeserver, a MatrixRTC service and Element"]
fn mixed_group_calls() { group_call(false, true); }

#[test]
#[ignore = "needs a homeserver, a MatrixRTC service and Element"]
fn ringing() {
    let root = root("ringing");
    let (ann, el, room) = together(&root, true);
    let empty = format!("!T.room({room:?}).currentState.getStateEvents('org.matrix.msc3401.call.member').some(e=>e.getContent().application)");
    let call = || {
        el.run(&format!("mxDispatcher.dispatch({{action:'view_room',room_id:{room:?},view_call:true,metricsTrigger:undefined}}); 1"));
        el.call("the call joined", "(()=>{const b=document.querySelector('[data-testid=lobby_joinCall]');if(b&&!b.disabled){b.click();return false}return !!document.querySelector('[data-testid=incall_leave]')})()");
    };
    let mut r = Report::default();
    r.step("Tessera's call ringing in Element, and turned down", || {
        ann.send(Command::StartCall { room: room.clone(), video: true });
        el.until("the ring", "/\\bcall\\b/i.test(document.querySelector('.mx_ToastContainer')?.innerText ?? '')");
        el.shot("ringing");
        el.until("the button to decline", "T.press(/^Decline$/i, document.querySelector('.mx_ToastContainer'))");
        el.until("silence", "!/\\bcall\\b/i.test(document.querySelector('.mx_ToastContainer')?.innerText ?? '')");
        ann.send(Command::LeaveCall);
        see(&ann, "the end", |s| s.call.is_none().then_some(()));
        // Joining a call that others seem to be in rings nobody.
        el.until("nobody in the call", &empty);
    });
    r.step("Element's call ringing in Tessera, and turned down", || {
        call();
        let ring = see(&ann, "the ring", |s| s.ringing.clone());
        assert!(!ring.direct && ring.room == room && el.user.contains(&ring.caller), "{ring:?}");
        ann.send(Command::DeclineCall);
        see(&ann, "silence", |s| s.ringing.is_none().then_some(()));
        el.until("Element giving up", &empty);
        el.until("the refusal in the room", "document.body.innerText.includes('Call declined')");
    });
    r.step("a second call from Element, answered", || {
        call();
        see(&ann, "the ring", |s| s.ringing.clone());
        ann.send(Command::StartCall { room: room.clone(), video: false });
        see(&ann, "Element's sound", |s| person(s, &el.user, |p| p.heard && !p.locked));
        ann.send(Command::LeaveCall);
        see(&ann, "the end", |s| s.call.is_none().then_some(()));
    });
    r.end();
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "needs a homeserver and Element"]
fn running_rooms() {
    use rooms::Action;
    let root = root("rooms");
    let el = Element::start(&register("eve"), false);
    let ann = sign_up(&root.join("a"), &fresh("ann"));
    let me = ann.state().me.user_id.clone();
    let mut r = Report::default();
    let made = |name: &str, extra: &str| el.run(&format!("T.cli.createRoom({{name:{name:?},{extra}}}).then(r=>r.room_id)")).as_str().unwrap().to_owned();
    r.step("a room made in Element, joined from Tessera", || {
        let room = made("Eve's room", &format!("topic:'Plants',invite:[{me:?}],initial_state:[{{type:'m.room.encryption',state_key:'',content:{{algorithm:'m.megolm.v1.aes-sha2'}}}}]"));
        see(&ann, "the invitation", |s| s.rooms.iter().any(|x| x.id == room && x.membership == Membership::Invited && x.name == "Eve's room").then_some(()));
        ann.send(Command::Join(room.clone()));
        see(&ann, "the room", |s| s.rooms.iter().any(|x| x.id == room && x.membership == Membership::Joined && x.encrypted && x.topic == "Plants").then_some(()));
        el.open_room(&room);
        el.until("ann in it", &format!("T.room({room:?}).getMember({me:?})?.membership==='join'"));
        el.say("welcome");
        see(&ann, "the first text", |s| find(s, "welcome").map(|_| ()));
        el.run(&format!("(async()=>{{const c=document.createElement('canvas');c.width=c.height=64;const g=c.getContext('2d');g.fillStyle='#0a0';g.fillRect(0,0,64,64);const u=await T.cli.uploadContent(await new Promise(r=>c.toBlob(r,'image/png')));await T.cli.sendStateEvent({room:?},'m.room.avatar',{{url:u.content_uri}},'');await T.cli.setRoomName({room:?},'Garden');return 1}})()"));
        see(&ann, "name and picture", |s| s.rooms.iter().any(|x| x.id == room && x.name == "Garden" && x.avatar.is_some()).then_some(()));
        ann.send(Command::SetDisplayName("Ann B".into()));
        el.until("ann's new name", &format!("T.room({room:?}).getMember({me:?}).name==='Ann B'"));
        el.run("T.cli.setDisplayName('Eve C').then(()=>1)");
        see(&ann, "Element's new name", |s| s.members.iter().any(|m| m.user_id == el.user && m.name == "Eve C").then_some(()));
        ann.send(Command::Leave(room.clone()));
        el.until("ann gone", &format!("T.room({room:?}).getMember({me:?})?.membership==='leave'"));
    });
    ann.send(Command::CreateRoom { name: "Hall".into(), topic: String::new(), encrypted: false, public: false, space: false, video: false });
    let room = wait(&ann, "the room", |s| s.rooms.iter().find(|x| x.name == "Hall" && x.id == s.timeline.room).map(|x| x.id.clone()));
    let act = |a: Action| ann.send(Command::Room { room: room.clone(), action: a });
    r.step("Element knocking, and let in by Tessera", || {
        act(Action::SetJoin("knock".into()));
        see(&ann, "the rule", |s| (s.details.join == "knock").then_some(()));
        el.run(&format!("T.cli.knockRoom({room:?},{{reason:'Please',viaServers:['tessera.test']}}).then(()=>1)"));
        see(&ann, "someone at the door", |s| { if s.details.knocking.is_empty() { act(Action::Load); std::thread::sleep(Duration::from_millis(300)); } s.details.knocking.iter().any(|m| m.user_id == el.user).then_some(()) });
        act(Action::LetIn(el.user.clone()));
        el.join(&room);
        see(&ann, "Element inside", |s| s.members.iter().any(|m| m.user_id == el.user && !m.invited).then_some(()));
    });
    r.step("Tessera knocking, and let in by Element", || {
        let door = made("Door", "initial_state:[{type:'m.room.join_rules',state_key:'',content:{join_rule:'knock'}}]");
        ann.send(Command::Knock { room: door.clone(), reason: "Hello".into() });
        el.until("someone at the door", &format!("T.room({door:?})?.getMember({me:?})?.membership==='knock'"));
        el.run(&format!("T.cli.invite({door:?},{me:?}).then(()=>1)"));
        see(&ann, "the invitation", |s| s.rooms.iter().any(|x| x.id == door && x.membership == Membership::Invited).then_some(()));
        ann.send(Command::Join(door.clone()));
        see(&ann, "the room", |s| s.rooms.iter().any(|x| x.id == door && x.membership == Membership::Joined).then_some(()));
    });
    r.step("settings from Tessera", || {
        ann.send(Command::OpenRoom(room.clone()));
        see(&ann, "the room", |s| (s.timeline.room == room && !s.timeline.loading).then_some(()));
        ann.send(Command::SetRoomTopic { room: room.clone(), topic: "By Ann".into() });
        el.until("the topic", &format!("T.room({room:?}).currentState.getStateEvents('m.room.topic','')?.getContent().topic==='By Ann'"));
        act(Action::UserLevel { user: el.user.clone(), value: 50 });
        el.until("the role", &format!("T.room({room:?}).getMember(T.cli.getUserId()).powerLevel===50"));
        act(Action::SetHistory("invited".into()));
        el.until("the history rule", &format!("T.room({room:?}).getHistoryVisibility()==='invited'"));
        let alias = format!("#{}:tessera.test", fresh("hall"));
        act(Action::AddAlias(alias.clone()));
        el.until("the address", &format!("T.room({room:?}).getCanonicalAlias()==={alias:?}"));
        act(Action::AddWidget { name: "Plan".into(), url: "https://plan.example/".into() });
        el.until("the widget", &format!("T.room({room:?}).currentState.getStateEvents('im.vector.modular.widgets').some(e=>e.getContent().name==='Plan'&&e.getContent().url)"));
        act(Action::Encrypt);
        el.until("encryption", &format!("T.room({room:?}).hasEncryptionStateEvent()"));
        el.open_room(&room);
        el.until("no broken lines", "T.tiles().every(e=>!/Can.t load this message/.test(e.innerText))");
        say(&ann, "now encrypted");
        el.until("the encrypted text", "T.shows('now encrypted')");
    });
    r.step("a moderator's work in Element", || {
        el.run(&format!("T.cli.setRoomTopic({room:?},'By Eve').then(()=>1)"));
        see(&ann, "the topic", |s| s.rooms.iter().any(|x| x.id == room && x.topic == "By Eve").then_some(()));
        let id = say(&ann, "delete me");
        el.until("the message", "T.shows('delete me')");
        el.run(&format!("T.cli.redactEvent({room:?},{id:?},undefined,{{reason:'rude'}}).then(()=>1)"));
        see(&ann, "the deletion", |s| body(s, |m| (m.event_id.as_ref() == Some(&id) && m.body == Body::Redacted).then_some(())));
    });
    r.step("a space from Tessera with the room in it", || {
        ann.send(Command::CreateRoom { name: "Yard".into(), topic: String::new(), encrypted: false, public: false, space: true, video: false });
        let space = see(&ann, "the space", |s| s.rooms.iter().find(|x| x.name == "Yard" && x.is_space).map(|x| x.id.clone()));
        act(Action::PutInSpace { space: space.clone(), on: true });
        see(&ann, "the room in it", |s| s.space_children.get(&space).filter(|c| c.contains(&room)).map(|_| ()));
        ann.send(Command::Invite { room: space.clone(), user: el.user.clone() });
        el.until("the invitation", &format!("T.room({space:?})?.getMyMembership()==='invite' && T.room({space:?}).isSpaceRoom()"));
        el.run(&format!("T.cli.joinRoom({space:?}).then(()=>1)"));
        el.until("the room below it", &format!("T.cli.getRoomHierarchy({space:?}).then(h=>h.rooms.some(x=>x.room_id==={room:?}))"));
    });
    r.step("a space from Element", || {
        let child = made("Below", &format!("invite:[{me:?}]"));
        let space = made("Eve's space", &format!("creation_content:{{type:'m.space'}},invite:[{me:?}],initial_state:[{{type:'m.space.child',state_key:{child:?},content:{{via:['tessera.test']}}}}]"));
        for x in [&space, &child] { see(&ann, "the invitation", |s| s.rooms.iter().any(|y| y.id == *x && y.membership == Membership::Invited).then_some(())); ann.send(Command::Join(x.clone())); see(&ann, "the room", |s| s.rooms.iter().any(|y| y.id == *x && y.membership == Membership::Joined).then_some(())); }
        see(&ann, "the room in the space", |s| (s.rooms.iter().any(|y| y.id == space && y.is_space) && s.space_children.get(&space).is_some_and(|c| c.contains(&child))).then_some(()));
    });
    r.step("removed, banned and forgiven by Tessera", || {
        ann.send(Command::Kick { room: room.clone(), user: el.user.clone(), reason: "Break".into() });
        el.until("the removal", &format!("T.room({room:?}).getMyMembership()==='leave'"));
        ann.send(Command::Ban { room: room.clone(), user: el.user.clone(), reason: "Enough".into() });
        el.until("the ban", &format!("T.room({room:?}).getMyMembership()==='ban'"));
        act(Action::Unban(el.user.clone()));
        see(&ann, "nobody banned", |s| s.details.banned.is_empty().then_some(()));
        ann.send(Command::Invite { room: room.clone(), user: el.user.clone() });
        el.until("a new invitation", &format!("T.room({room:?}).getMyMembership()==='invite'"));
        el.run(&format!("T.cli.joinRoom({room:?}).then(()=>1)"));
        el.until("back inside", &format!("T.room({room:?}).getMyMembership()==='join'"));
    });
    r.step("an upgraded room", || {
        el.open_room(&room);
        act(Action::Upgrade("12".into()));
        let new = see(&ann, "the new room", |s| s.rooms.iter().find(|x| x.name == "Hall" && x.id != room).map(|x| x.id.clone()));
        el.until("the notice in the old one", "/replaced|upgraded|continues/i.test(document.querySelector('.mx_RoomView')?.innerText)");
        el.until("the way to it", &format!("T.room({room:?}).currentState.getStateEvents('m.room.tombstone','')?.getContent().replacement_room==={new:?}"));
    });
    r.step("no errors", || no_errors(&[&ann]));
    r.end();
    let _ = std::fs::remove_dir_all(root);
}
