pragma Singleton
import QtQuick

// The icons that the design system doesn't have.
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
}
