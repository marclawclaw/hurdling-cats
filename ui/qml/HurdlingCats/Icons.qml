pragma Singleton
import QtQuick

import Logos.Icons

// The icons that the design system doesn't have, and those of its own that stand for a state: see Glyph.
QtObject {
    // The design system's is black, which an icon button can't tint.
    readonly property url info: Qt.resolvedUrl("../icons/info.svg")
    readonly property url plus: Qt.resolvedUrl("../icons/plus.svg")
    readonly property url pin: Qt.resolvedUrl("../icons/pin.svg")
    readonly property url mute: Qt.resolvedUrl("../icons/mute.svg")
    readonly property url reply: Qt.resolvedUrl("../icons/reply.svg")
    readonly property url thread: Qt.resolvedUrl("../icons/thread.svg")
    readonly property url react: Qt.resolvedUrl("../icons/react.svg")
    readonly property url down: Qt.resolvedUrl("../icons/down.svg")
    readonly property url send: Qt.resolvedUrl("../icons/send.svg")
    readonly property url image: Qt.resolvedUrl("../icons/image.svg")
    readonly property url chat: Qt.resolvedUrl("../icons/chat.svg")
    readonly property url channel: Qt.resolvedUrl("../icons/channel.svg")
    readonly property url person: Qt.resolvedUrl("../icons/person.svg")
    readonly property url group: Qt.resolvedUrl("../icons/group.svg")
    readonly property url edit: Qt.resolvedUrl("../icons/edit.svg")
    readonly property url mail: Qt.resolvedUrl("../icons/mail.svg")
    readonly property url archive: Qt.resolvedUrl("../icons/archive.svg")
    readonly property url clock: Qt.resolvedUrl("../icons/clock.svg")
    readonly property url checks: Qt.resolvedUrl("../icons/checks.svg")
    readonly property url clip: Qt.resolvedUrl("../icons/clip.svg")
    readonly property url mic: Qt.resolvedUrl("../icons/mic.svg")
    readonly property url play: Qt.resolvedUrl("../icons/play.svg")
    readonly property url stop: Qt.resolvedUrl("../icons/stop.svg")
    readonly property url lock: Qt.resolvedUrl("../icons/lock.svg")
    readonly property url verified: Qt.resolvedUrl("../icons/verified.svg")

    readonly property url check: LogosIcons.check
    readonly property url warning: LogosIcons.warning
    readonly property url trash: LogosIcons.trash
    readonly property url search: LogosIcons.search
}
