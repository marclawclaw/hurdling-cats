pragma Singleton
import QtQuick

import Logos.Theme

// The colours that tell people and places apart. None can be taken for orange (for you), red (failed) or
// yellow (needs attention).
QtObject {
    readonly property list<color> all: ["#6FAEEB", "#D2BE9C", "#B798E6", "#52BDAC", "#E3A3C8", "#A3BD78", "#B4C2EE", "#8CD8E8"]

    // `tint` as Logic.face has it: -1 is you.
    function of(tint) {
        return tint < 0 ? Theme.palette.accentOrange : all[tint]
    }

    // Opaque, so that the letter reads as well on a selected row as anywhere.
    function fill(tint) {
        return Qt.tint(Theme.palette.background, Theme.colors.getColor(of(tint), 0.2))
    }
}
