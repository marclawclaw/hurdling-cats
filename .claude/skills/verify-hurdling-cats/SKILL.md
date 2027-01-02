---
name: verify-hurdling-cats
description: Drive the real Hurdling Cats app in Logos Basecamp as a person would, and prove a change works with a video and screenshots. Use after changing the UI, the hub, the Matrix, Logos Chat, Freenet, Ratspeak or Signal adapter or a settings app, when asked to run, show, film or screenshot the app, or before saying that a feature works.
---

# Verify Hurdling Cats

Hurdling Cats is a chat app inside Logos Basecamp, a Qt desktop app. The script [`app`](app) starts a real Basecamp with the modules of this working tree, and works it with a real pointer and keyboard. It films what happens. A proof is **a video and screenshots, looked at by you**, together with the log of the steps.

Each run has its own display, profile, home, homeserver and ports. It doesn't touch the person's Basecamp or desktop, and runs can go side by side. It needs Linux, Nix with flakes, and Python 3; all else comes from Nix.

## The short way

From the root of the repository:

```sh
app=.claude/skills/verify-hurdling-cats/app
$app build                      # after each change; new files must be known to git (git add)
$app start && $app doctor
$app follow read-and-send       # one feature of features/, filmed
$app stop                       # prints where the evidence is
```

Then open the screenshots and the `-sheet.png` of the video with your image viewer tool, and check that they show what you are about to claim.

For features side by side, name the runs, and have at most three at a time: `RUN=unread $app start`, `RUN=unread $app follow unread`, `RUN=unread $app stop`.

## Launch

- `app build` builds Basecamp, the hub, the UI, the mock and Matrix adapters with their settings apps, and the tools. The first time takes several minutes, because Basecamp is compiled; after that, only what changed.
- `app start` starts from an empty profile in about 5 seconds. "Ready" means that Basecamp shows Hurdling Cats, and that the homeserver answers and has its users. It refuses if the working tree changed since the build.
- No account is connected then. `app connect mock` and `app connect matrix` do that through the UI. What it takes is in [connect-account](features/connect-account.md).
- `app stop` ends it.

## Doctor

`app doctor` changes nothing. It checks that Basecamp, the display and the homeserver run, that they were built from this working tree, that the inspector's port belongs to this run, and that the homeserver lets bob in. Run it first when anything looks off. The logs are with the evidence: `basecamp.log`, `homeserver.log`, `sway.log`, `recorder.log`.

## Drive

Read [`features/README.md`](features/README.md), then the file of the feature. If the change isn't covered by one, drive it by hand and add it.

```sh
$app film my-change                      # start the video
$app list                                # what is on screen: name, then text
$app click "row=Weekend hike"            # a chat in the list, by its title
$app click messageField
$app type messageField "Hello"
$app key Return
$app wait sentState Sent                 # a check: fails after 20 seconds
$app heard bob "Hello"                   # did the other side get it, once?
$app shot sent
$app cut                                 # end the video
```

`app help` has all commands and the forms of a handle. Chain steps with `&&` or `set -e`: after a failed step, keys would go to the wrong place.

- Several things with the same name on screen: `@1`, `@2`, from the top.
- `on screen` doesn't notice what lies under a dialog. If a click does nothing, take a screenshot.
- Basecamp's own dialogs have no names. Use their texts, such as `text=Open@1`.
- More handles: `grep -rn objectName ui/qml protocols/*/settings/Main.qml`.

## Evidence

It is in `target/verify-hurdling-cats/evidence/<date>-<time>-<run>/`, which git ignores:

| File | What |
|---|---|
| `<feature>.mp4` | The video, in real time, with the pointer |
| `<feature>-sheet.png` | Twelve stills from it, so that you can look at the video |
| `<feature>-<nn>-<name>.png` | The screenshots, in order |
| `steps.log` | Each command with its time and result, and the commit that was built |

What counts as a proof:

- **What a person does.** Clicks and keys only. Setting a property or calling a function through the inspector proves nothing about the app.
- **The action and the result.** Film from before the action. Take a screenshot before and after.
- **The other side too.** For what is sent or told, ask the homeserver: `heard`, `told`, `untold`, `matrix`.
- **You looked.** A run can pass while the picture shows something else. Before you claim it, find the claim in a picture.
- **Stand-ins named.** The mock has no network behind it, and the homeserver is a local one. Say which of the two a proof used. Logos Chat is only in runs made with `build logos` and `start logos`: it goes over the public network `logos.dev` with throwaway accounts, to a peer that runs Logos' own chat module. With `LOCAL=1 app start logos` that network is one of the run's own, which `app network cut` takes away, and with `MIX=1` too it has a mix network. With `COMMUNITY=1 PEER=phi` the peer is on a family's private network, which the app joins with its invitation. With `PEER=phi` the peer runs our chat module, which groups, replies and reactions need. Freenet is only in runs made with `build freenet` and `start freenet`: two real nodes that only find each other, and a peer with River's own `riverctl`. Ratspeak is only in runs made with `build ratspeak` and `start ratspeak`: two real nodes on this computer, connected directly. Signal is only in runs made with `build signal` and `start signal`: a build of the adapter that talks to the mock server of Signal Desktop's own tests, never to Signal. Never use real accounts.

Give the person the video and the screenshots that show the claim, not only their paths: send the files if you have a tool for it. Say what was not covered.

## Cleanup

`app stop` ends every process that this run started, and only those: they carry the run's id in their environment. It deletes the run's directory in `/tmp`, and keeps the evidence. Run it after a failed try as well. If `app start` says that a run exists, that is a run nobody stopped; look at `app doctor`, then stop it.

Evidence is never deleted by the script. Old runs, and `builds/` beside them, can go when nobody needs them. Without `builds/`, Nix may throw away the built Basecamp, and the next build takes several minutes again.

## What this doesn't cover

- The person's own desktop, screen scaling, graphics card or keyring: a run has a software-drawn display of 1280 by 800, and no keyring until `app keyring` gives it one of its own.
- How long things take. The machine draws everything itself.
- Rare orders of events. For those there are the skills `verify-sending-once` and `verify-read-by-person`.

When the app has changed and a recipe no longer fits, bring the map back in line with `/pstack:maintain-verification-skill`.
