//! This computer's screen in the headset, as Settings and the overlay both name it (batch 1237): whether it is offered here, and the words of the
//! button that opens it. The screen itself is `overlay::floating::screen`.

/// It is there to be opened: its capture and its mouse are Windows'.
pub const OFFERED: bool = cfg!(windows);

/// What Settings calls its button on the wrist, and says of it.
pub const TITLE: &str = orbiters_i18n::mark("Computer screen button");
pub const WHY: &str = orbiters_i18n::mark("A second button beside the watch shows this computer's screen before you in VR. Your laser is its mouse: pull the trigger to click, hold it still for a right click, push the stick to scroll. Grip the screen to move it; while you hold it, the stick brings it nearer, sends it away and sizes it. Only you see it. The buttons under it choose the monitor or one window, open a keyboard, make your next click a right click, bend it and hang it on a hand.");
