//! The public servers that Ratspeak's own app offers, for people who know none. Nothing connects to one until it is chosen.
//!
//! The node knows their addresses but has no call that lists them, so this is a copy of what Ratspeak 1.0.3 shows
//! (`PUBLIC_TCP_SERVERS` in its `modals.js`). Compare the two when the node is updated. The live test finds an address
//! that the node no longer knows.

use serde::Serialize;

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Server {
    /// The node's name for it.
    pub id: &'static str,
    pub name: &'static str,
    pub host: &'static str,
    pub port: u16,
    pub runs_it: RunBy,
    /// Where it is, if that is known.
    pub place: &'static str,
    /// What to know before connecting. The person has to have seen it.
    pub limits: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunBy {
    Ratspeak,
    Community,
}

const fn ratspeaks(id: &'static str, name: &'static str, host: &'static str, port: u16, limits: &'static str) -> Server {
    Server { id, name, host, port, runs_it: RunBy::Ratspeak, place: "", limits }
}

const fn communitys(id: &'static str, name: &'static str, host: &'static str, port: u16, place: &'static str) -> Server {
    Server { id, name, host, port, runs_it: RunBy::Community, place, limits: "" }
}

const DIAMONDS: &str = "Diamond shuts out whoever has 50 others connected through them, or more than 20 connections from one IP \
                        address. The first time that lasts 24 hours, the second 7 days, and after that 30 days each.";

pub const ALL: [Server; 10] = [
    ratspeaks("ratspeak-ruby", "Ruby", "1.ratspeak.org", 4141, ""),
    ratspeaks("ratspeak-emerald", "Emerald", "2.ratspeak.org", 4242, ""),
    ratspeaks("ratspeak-diamond", "Diamond", "3.ratspeak.org", 4343, DIAMONDS),
    communitys("apollo-rns", "Apollo RNS", "rns.not-a-number.io", 4242, "Belgium"),
    communitys("michmesh", "MichMesh", "rns.michmesh.net", 7822, "Michigan, US"),
    communitys("one-big-network", "One-Big-Network", "rns.one-big.network", 4242, "Germany"),
    communitys("rmap", "RMAP", "rmap.world", 4242, "Italy"),
    communitys("swiss-rns", "Swiss RNS", "swiss-rns.cl0ud.ch", 4242, "Switzerland"),
    communitys("utn-oregon", "UTN Oregon", "rns.utn.lol", 4965, "Oregon, US"),
    communitys("washmesh", "Washmesh", "reticulum.washmesh.net", 7242, "Washington, US"),
];

/// The one at this address, which others may spell with capitals or a dot at the end.
pub fn at(host: &str, port: u16) -> Option<&'static Server> {
    let host = host.trim_end_matches('.');
    ALL.iter().find(|s| s.host.eq_ignore_ascii_case(host) && s.port == port)
}
