# Files and voice messages in Logos Chat

A person sends somebody a small file or says something into the microphone, and plays and saves what they get. All of it goes in the same small pieces as [pictures](./logos-pictures.md), so at most 40 KB fits: about 50 seconds of speech.

## Sub-features

- `file` sends a file as it is, with words or without.
- `save` puts a file they sent in Downloads, under the name it has.
- `voice` records and sends at once. The other person hears what was said.
- `listen` stops first, so that one hears it before it goes, or throws it away.
- `play` plays one they sent, and shows how far it is.
- `too-large` says so, and sends nothing.

## How to get to it (user POV)

- Open a Logos Chat. The paperclip is left of the field, the microphone right of it.

## Driving it with app

Preconditions:

- `build logos`, then `PEER=phi` before `start logos`, so that the peer runs our fork of Logos' chat module. Where `logos.dev` can't be reached, add `LOCAL=1`, and say so with the proof.
- There are files: `app paper "trip plan.txt" 21000`, `app paper "packing list.txt" 9000` and `app paper "whole album.txt" 41000`.

- **Start the video, and connect.** `app film logos-files-and-voice`, `app connect logos`, `app click sidebar.app.hurdling_cats_logos_ui`, `app wait connection Connected 120`, `app click sidebar.app.hurdling_cats_ui`.
- **Start a chat.** `app key ctrl+n`, `app click addressField`, `app type addressField {peer}`, `app click startButton`, `app wait messageField "" 60`, `app click messageField`, `app type messageField "Ready for the trip?"`, `app key Return`, `app peer heard "Ready for the trip?"`, `app shot before`.
- **Send a file.** `app click attachButton`, `app pick "trip plan.txt"`, `app wait fileName "trip plan.txt"`, `app click messageField`, `app type messageField "Here is the plan"`, `app shot picked`, `app key Return`, `app wait "text=Here is the plan"`, `app filed peer "trip plan.txt" "Here is the plan"`, `app wait sentState "Sent, arrival not confirmed" 60`, `app shot sent-file`.
- **Save one.** `app file peer "packing list.txt" "Take these"`, `app wait "text=Take these" "" 60`, `app wait "fileName=packing list.txt"`, `app click saveFile@2`, `app pause 1`, `app shot saving`, `app save`, `app saved "packing list.txt"`, `app wait toast "Saved as packing list.txt."`, `app shot saved`.
- **Say something.** `app click recordButton`, `app wait recordedTime "of 0:5"`, `app speak "Hello from the roof, the moon is very bright tonight"`, `app shot recording`, `app click sendRecording`, `app gone recorder`, `app voiced peer "Hello from the roof, the moon is very bright tonight"`, `app wait playButton`, `app pause 2`, `app shot sent-voice`.
- **Play one.** `app voice peer "We should buy some more fish for the kittens on Sunday"`, `app wait playButton@2 "" 60`, `app pause 1`, `app listen`, `app click playButton@2`, `app pause 2`, `app shot playing`, `app hears "We should buy some more fish for the kittens on Sunday"`, `app wait fileAbout@4 "!of"`.
- **Listen first, and throw it away.** `app click recordButton`, `app speak "Never mind"`, `app click stopRecording`, `app wait playButton@3`, `app shot listen-first`, `app click detach`, `app gone detach`, `app click recordButton`, `app wait recordedTime Recording`, `app key Escape`, `app gone recorder`.
- **Too large.** `app click attachButton`, `app pick "whole album.txt"`, `app wait toast "Couldn't attach it"`, `app shot too-large`.
- **Restart.** `app restart`, `app click sidebar.app.hurdling_cats_ui`, `app wait "rowLine=Voice message" "" 60`, `app click "rowLine=Voice message"`, `app wait playButton@2`, `app listen`, `app click playButton@2`, `app hears "We should buy some more fish for the kittens on Sunday"`, `app shot again`.
- **Proof.** End the video: `app cut`. What the peer got and what came out of the speakers are with the evidence, as `.ogg` and `.wav`.

## Gotchas

- The run has a sound server of its own, PipeWire, without a sound card. `app speak` plays espeak-ng's voice into its microphone. The video has no sound.
- `hears` and `voiced` compare how loud it is over time with the voice saying the text. Another sentence is alike by about 0.4, and the right one by more than 0.95.
- The peer's side is written from the specification and uses ffmpeg, and not our adapter's or hub's code.
- Not driven: a full recording, no microphone and no sound server. Tests of the UI cover the first two with a stand-in. Groups and lost pieces are in the adapter's tests.
