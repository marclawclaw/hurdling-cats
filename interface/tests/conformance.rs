//! The mock passes, and each check catches a provider that breaks what it checks.

use hurdling_cats_interface::conformance::{self as suite, Check};
use hurdling_cats_interface::contract::*;
use hurdling_cats_interface::mock::{ACCOUNT, Config, Mock};
use hurdling_cats_interface::{Can, Message, Older, Window};

#[derive(Clone, Copy, PartialEq)]
enum Fault {
    OldContract,
    SameConversationTwice,
    RepeatedKey,
    RepeatsAcrossPages,
    SkipsBetweenPages,
    NeverStarts,
    IgnoresLimit,
    NoMaximum,
    WrongCodeForUnknown,
    EmptyForUnknownAccount,
    OffersWhereClosed,
    SendsAgain,
    TakesAnyRun,
    ActsWithoutOffering,
    OffersWithoutActing,
    EditDoesNothing,
    RetriesAnything,
    HidesAChannel,
    ListsThreads,
    ThreadsLeak,
    NamesByAddress,
    TakesABlankName,
    MakesUnofferedGroups,
    MakesChannels,
    InvitesUnoffered,
    InvitesTheGoodOnes,
    HidesTheBadAddress,
    LinksUnoffered,
    InvitesOtherwise,
    RepeatsALink,
    HidesWhatALinkMeans,
    OffersChangesWhereClosed,
    OffersToRemoveUs,
    ChangesUnoffered,
    LeavesUnoffered,
    TakesABlankNewName,
    RenamesNothing,
    KeepsTheRole,
    KeepsThoseRemoved,
    WritesWhereLeft,
    ImagesUnoffered,
    SendsAnotherImage,
    LosesTheCaption,
}

struct Broken {
    mock: Mock,
    fault: Fault,
}

impl Provider for Broken {
    fn info(&self) -> Result<Info> {
        let mut info = self.mock.info()?;
        if self.fault == Fault::OldContract {
            info.contract = "0.0.9".into();
        }
        Ok(info)
    }

    fn accounts(&self) -> Result<Vec<Account>> {
        let mut all = self.mock.accounts()?;
        match self.fault {
            Fault::MakesUnofferedGroups => all.iter_mut().for_each(|a| a.new_groups = Invites::None),
            Fault::InvitesOtherwise => all.iter_mut().for_each(|a| a.new_groups = Invites::Link),
            _ => {}
        }
        Ok(all)
    }

    fn conversations(&self, account: &str) -> Result<Vec<Conversation>> {
        if self.fault == Fault::EmptyForUnknownAccount && account != ACCOUNT {
            return Ok(Vec::new());
        }
        let mut all = self.mock.conversations(account)?;
        if self.fault == Fault::SameConversationTwice {
            all.push(all[0].clone());
        }
        match self.fault {
            Fault::MakesChannels => all.iter_mut().filter(|c| c.name == "conformance").for_each(|c| c.kind = Kind::Channel),
            Fault::InvitesUnoffered => all.iter_mut().for_each(|c| c.invites = Invites::None),
            Fault::OffersChangesWhereClosed => all.iter_mut().for_each(|c| c.can = vec![GroupCan::Rename]),
            Fault::ChangesUnoffered => all.iter_mut().for_each(|c| c.can.clear()),
            Fault::LeavesUnoffered => all.iter_mut().for_each(|c| c.leaving = Leaving::None),
            Fault::HidesAChannel => all.retain(|c| c.id != "general"),
            Fault::NamesByAddress => all.iter_mut().for_each(|c| c.name = c.peer.clone().unwrap_or_default()),
            Fault::ListsThreads => {
                let root = &self.mock.window(ACCOUNT, "general", None, 9)?.messages[0];
                let id = root.thread.as_ref().unwrap().conversation.clone();
                all.push(Conversation { id, ..all[0].clone() });
            }
            _ => {}
        }
        Ok(all)
    }

    fn spaces(&self, account: &str) -> Result<Vec<Space>> {
        self.mock.spaces(account)
    }

    fn threads(&self, account: &str, conversation: &str) -> Result<Vec<Message>> {
        self.mock.threads(account, conversation)
    }

    fn members(&self, account: &str, conversation: &str) -> Result<Vec<Member>> {
        let mut all = self.mock.members(account, conversation)?;
        if self.fault == Fault::OffersToRemoveUs {
            all.iter_mut().for_each(|m| m.can = vec![MemberCan::Remove]);
        }
        Ok(all)
    }

    fn window(&self, account: &str, conversation: &str, before: Option<&str>, limit: u32) -> Result<Window> {
        let asked = match self.fault {
            Fault::IgnoresLimit => limit.saturating_add(1),
            _ => limit,
        };
        let mut w = self.mock.window(account, conversation, before, asked)?;
        match self.fault {
            Fault::NoMaximum if limit > MAX_WINDOW => {
                while w.older == Older::More {
                    let first = w.messages[0].key.clone();
                    let mut older = self.mock.window(account, conversation, Some(&first), MAX_WINDOW)?;
                    older.messages.append(&mut w.messages);
                    w = older;
                }
            }
            Fault::RepeatedKey if w.messages.len() > 1 => w.messages[1].key = w.messages[0].key.clone(),
            Fault::RepeatsAcrossPages => {
                if let Some(key) = before {
                    let all = self.mock.window(account, conversation, None, MAX_WINDOW)?;
                    w.messages.extend(all.messages.into_iter().find(|m| m.key == key));
                }
            }
            Fault::SkipsBetweenPages if before.is_some() && w.messages.len() > 1 => {
                w.messages.pop();
            }
            Fault::NeverStarts => w.older = Older::More,
            Fault::OffersWhereClosed => w.messages.iter_mut().for_each(|m| m.can = vec![Can::Reply]),
            Fault::OffersWithoutActing => {
                for m in w.messages.iter_mut().filter(|m| m.sender.me && !m.can.contains(&Can::Edit)) {
                    m.can.push(Can::Edit);
                }
            }
            _ => {}
        }
        Ok(w)
    }

    fn image(&self, account: &str, conversation: &str, key: &str) -> Result<String> {
        match self.fault {
            Fault::ImagesUnoffered => Ok("x".into()),
            _ => self.mock.image(account, conversation, key),
        }
    }

    fn act(&self, account: &str, conversation: &str, mut action: Action) -> Result<Option<String>> {
        match (self.fault, &mut action) {
            (Fault::SendsAgain, Action::Send { request, .. }) => {
                static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                request.push_str(&N.fetch_add(1, std::sync::atomic::Ordering::Relaxed).to_string());
            }
            (Fault::TakesAnyRun, Action::Send { run, .. }) => *run = suite::run_of(&self.mock, account),
            (Fault::OffersWithoutActing, Action::Edit { .. }) => {
                return Err(Error::new(Code::NotPossible, "no"));
            }
            // Every send goes to the conversation, whatever thread it was for.
            (Fault::ThreadsLeak, Action::Send { .. }) => {
                return self.mock.act(account, conversation.split('/').next().unwrap(), action);
            }
            (Fault::SendsAnotherImage, Action::Send { image: Some(image), .. }) => image.data.push('='),
            (Fault::LosesTheCaption, Action::Send { text, image: Some(_), .. }) => text.clear(),
            (Fault::EditDoesNothing, Action::Edit { text, .. }) => text.clear(),
            (Fault::RetriesAnything, Action::Retry { .. }) => return Ok(None),
            (Fault::WritesWhereLeft, Action::Send { .. }) => {
                let ended = self
                    .mock
                    .conversations(account)?
                    .iter()
                    .any(|c| c.id == conversation && matches!(c.state, ConversationState::Ended(_)));
                return if ended { Ok(Some("x".into())) } else { self.mock.act(account, conversation, action) };
            }
            _ => {}
        }
        let result = self.mock.act(account, conversation, action);
        match (self.fault, result) {
            (Fault::WrongCodeForUnknown, Err(e)) if e.code == Code::NotFound => Err(Error::new(Code::Failed, e.message)),
            (Fault::ActsWithoutOffering, Err(e)) if e.code == Code::NotPossible => Ok(None),
            (_, result) => result,
        }
    }

    fn open_chat(&self, account: &str, address: &str) -> Result<String> {
        self.mock.open_chat(account, address)
    }

    fn create_group(&self, account: &str, name: &str) -> Result<String> {
        let blank = self.fault == Fault::TakesABlankName && name.trim().is_empty();
        self.mock.create_group(account, if blank { "blank" } else { name })
    }

    fn invite(&self, account: &str, conversation: &str, addresses: &[String]) -> Result<()> {
        match self.fault {
            Fault::InvitesTheGoodOnes => {
                addresses.iter().try_for_each(|a| self.mock.invite(account, conversation, std::slice::from_ref(a)))
            }
            Fault::HidesTheBadAddress => {
                self.mock.invite(account, conversation, addresses).map_err(|e| Error::new(e.code, "not an address"))
            }
            Fault::InvitesUnoffered => Ok(()),
            _ => self.mock.invite(account, conversation, addresses),
        }
    }

    fn invite_link(&self, account: &str, conversation: &str) -> Result<InviteLink> {
        let link = self.mock.invite_link(account, conversation);
        match self.fault {
            Fault::LinksUnoffered => Ok(InviteLink { link: "x".into(), note: "x".into() }),
            Fault::RepeatsALink => link.map(|l| InviteLink { link: "x".into(), ..l }),
            Fault::HidesWhatALinkMeans => link.map(|l| InviteLink { note: "".into(), ..l }),
            _ => link,
        }
    }

    fn accept_invite(&self, account: &str, conversation: &str) -> Result<()> {
        self.mock.accept_invite(account, conversation)
    }

    fn leave(&self, account: &str, conversation: &str) -> Result<()> {
        self.mock.leave(account, conversation)
    }

    fn manage(&self, account: &str, conversation: &str, change: Change) -> Result<()> {
        match (self.fault, &change) {
            (Fault::TakesABlankNewName, Change::Rename { name }) if name.trim().is_empty() => Ok(()),
            (Fault::RenamesNothing, Change::Rename { name }) if !name.trim().is_empty() => Ok(()),
            (Fault::KeepsTheRole, Change::SetRole { .. }) | (Fault::KeepsThoseRemoved, Change::Remove { .. }) => Ok(()),
            _ => self.mock.manage(account, conversation, change),
        }
    }
}

fn with_links() -> Mock {
    Mock::new(Config { invites: Invites::Link, ..Config::default() })
}

#[test]
fn the_mock_passes() {
    passes(Mock::default());
    passes(with_links());
    passes(Mock::new(Config { invites: Invites::Either, ..Config::default() }));
}

fn passes(mock: Mock) {
    assert_eq!(suite::reading(&mock), Ok(()));
    for conversation in ["direct", "group", "general"] {
        assert_eq!(suite::sending(&mock, ACCOUNT, conversation), Ok(()));
    }
    let new = mock.open_chat(ACCOUNT, "@carol:mock").unwrap();
    assert_eq!(suite::sending(&mock, ACCOUNT, &new), Ok(()));
    if mock.accounts().unwrap()[0].new_groups.by_address() {
        assert_eq!(suite::members_managed(&mock, ACCOUNT, "@carol:mock"), Ok(()));
    }
    assert_eq!(suite::reading(&mock), Ok(()));
}

fn caught(fault: Fault, check: impl Fn(&dyn Provider) -> Check, saying: &str) {
    caught_in(Mock::default, fault, check, saying);
}

fn caught_in(mock: fn() -> Mock, fault: Fault, check: impl Fn(&dyn Provider) -> Check, saying: &str) {
    assert_eq!(check(&mock()), Ok(()));
    let error = check(&Broken { mock: mock(), fault }).expect_err(saying);
    assert!(error.contains(saying), "wanted {saying:?} in {error:?}");
}

macro_rules! catches {
    ($($name:ident: $fault:ident, $check:ident, $saying:literal;)+) => {$(
        #[test]
        fn $name() {
            caught(Fault::$fault, suite::$check, $saying);
        }
    )+};
}

catches! {
    old_contract: OldContract, info, "not compatible";
    same_conversation_twice: SameConversationTwice, ids, "used twice";
    repeated_key: RepeatedKey, paging, "used twice";
    repeats_across_pages: RepeatsAcrossPages, paging, "on two pages";
    skips_between_pages: SkipsBetweenPages, paging, "loses or reorders";
    never_starts: NeverStarts, paging, "more but answers nothing";
    ignores_limit: IgnoresLimit, limits, "limit 1 answered 2";
    no_maximum: NoMaximum, limits, "more than 200";
    wrong_code_for_unknown: WrongCodeForUnknown, not_found, "wanted NotFound";
    empty_for_unknown_account: EmptyForUnknownAccount, not_found, "unknown account";
    hides_a_channel: HidesAChannel, spaces, "not listed";
    lists_threads: ListsThreads, threads, "listed as a conversation";
    names_by_address: NamesByAddress, names, "is the peer's address";
    offers_where_closed: OffersWhereClosed, closed_offer_nothing, "not joined";
    takes_a_blank_name: TakesABlankName, refused_groups, "blank name: wanted Invalid";
    makes_unoffered_groups: MakesUnofferedGroups, refused_groups, "wanted NotPossible, but it succeeded";
    invites_unoffered: InvitesUnoffered, refused_groups, "which it doesn't offer";
    hides_the_bad_address: HidesTheBadAddress, refused_groups, "which address is bad";
    offers_changes_where_closed: OffersChangesWhereClosed, managing, "not a group we are in";
    offers_to_remove_us: OffersToRemoveUs, managing, "which is ourselves";
    changes_unoffered: ChangesUnoffered, managing, "not offered: wanted NotPossible";
    leaves_unoffered: LeavesUnoffered, managing, "leave, which it doesn't offer";
    takes_a_blank_new_name: TakesABlankNewName, managing, "a blank name: wanted Invalid";
    images_unoffered: ImagesUnoffered, images, "which it doesn't have";
    links_unoffered: LinksUnoffered, refused_groups, "invite_link, which it doesn't offer";
}

#[test]
fn nothing_is_left_of_the_group_that_was_made() {
    let mock = Mock::default();
    let before = mock.conversations(ACCOUNT).unwrap();
    suite::group(&mock, ACCOUNT).unwrap();
    assert_eq!(mock.conversations(ACCOUNT).unwrap(), before);
}

#[test]
fn invites_the_good_ones() {
    let check = |p: &dyn Provider| {
        p.open_chat(ACCOUNT, "@carol:mock").unwrap();
        suite::refused_groups(p)
    };
    caught(Fault::InvitesTheGoodOnes, check, "somebody was invited");
}

#[test]
fn makes_channels() {
    caught(Fault::MakesChannels, |p| suite::group(p, ACCOUNT), "made Channel");
}

#[test]
fn invites_to_a_new_group_otherwise_than_the_account_says() {
    caught(Fault::InvitesOtherwise, |p| suite::group(p, ACCOUNT), "the account says Link, the group Addresses");
}

#[test]
fn renames_nothing() {
    caught(Fault::RenamesNothing, |p| suite::group(p, ACCOUNT), "rename: it succeeded, and never showed");
}

#[test]
fn keeps_the_role() {
    caught(Fault::KeepsTheRole, |p| suite::members_managed(p, ACCOUNT, "@carol:mock"), "a role: it succeeded, and never showed");
}

#[test]
fn keeps_those_removed() {
    caught(Fault::KeepsThoseRemoved, |p| suite::members_managed(p, ACCOUNT, "@carol:mock"), "remove: it succeeded, and never showed");
}

#[test]
fn writes_where_we_left() {
    caught(Fault::WritesWhereLeft, |p| suite::group(p, ACCOUNT), "send to a group that we left");
}

#[test]
fn links_that_say_too_little() {
    caught_in(with_links, Fault::RepeatsALink, |p| suite::group(p, ACCOUNT), "the same link twice");
    caught_in(with_links, Fault::HidesWhatALinkMeans, |p| suite::group(p, ACCOUNT), "no note");
}

macro_rules! catches_sending {
    ($($name:ident: $fault:ident, $check:ident, $saying:literal;)+) => {$(
        #[test]
        fn $name() {
            caught(Fault::$fault, |p| suite::$check(p, ACCOUNT, "direct"), $saying);
        }
    )+};
}

catches_sending! {
    takes_any_run: TakesAnyRun, send_to_another_run, "another run: wanted Unavailable";
    sends_again: SendsAgain, send_once, "the same request";
    acts_without_offering: ActsWithoutOffering, can_matches_act, "but it succeeded";
    offers_without_acting: OffersWithoutActing, can_matches_act, "which can offers";
    sends_another_image: SendsAnotherImage, image, "another file";
    loses_the_caption: LosesTheCaption, image, "is lost";
    edit_does_nothing: EditDoesNothing, can_matches_act, "still reads";
    threads_leak: ThreadsLeak, thread, "not in the next window";
    retries_anything: RetriesAnything, can_matches_act, "didn't fail";
}
