Orbiters - N4N0 0.3.13 carries everything since 0.3.12. From this version on, updates come on two channels: Nightly (builds as they are made, the default) and Stable; Settings › Updates chooses.

## New
- Social: your friends list with a conversation per friend, showing boops, invites and invite requests with their messages, plus shared instances and videos seen together.
- Messages have Copy, and one picture can go with an invite or invite request (VRChat Plus needed).
- Public Avatars gallery: featured public avatars and your public favourites, with filters, sort orders, full build details, a "You wore" list and an Equip button.
- Events now include your groups' events, events you follow and featured events, each with its source and a switch per source.
- World pages show themes, languages, platforms and "Worlds like this"; searching a theme such as "rain" finds matching worlds.
- Friend alerts: "Notify when..." on a friend (status, joinable instance, words in their status), a bell listing every alert, and the assistant can set them too.
- A complete uninstaller (Settings › About or Windows' Installed apps) and "Restart N4N0" from the close button or tray icon.
- VRChat's server status in the sidebar and overlay, with services, graphs, incidents and maintenance.
- Clean VRChat's cache and a "Quit everything" tool; Quick clean is a checklist with sizes, and Move VRC pics... copies VRChat's pictures safely.

## VR menu and overlay
- The ring opens with VRChat's own wheel (about 0.24 s hold) and no longer appears over VRChat's menus; the two stay in step much more reliably.
- Double tap of the menu button shows the big menu's tiles at once.
- The N4N0 button on your wrist opens a standalone menu in front of you, with a size setting for All tools.
- All tools is lighter; Social there is one chat screen, and Fast walk replaces the Assistant tile in the quick menu.
- The SteamVR dashboard tab now shows the window's Home.
- Quit everything darkens your view with each step and gives you 2 seconds to cancel.
- The quick menu overlay no longer vanishes after a minute, and switching windows on desktop no longer closes the menu.
- Fast walk turns itself off when SteamVR starts, unless you choose to keep it on.
- Camera tools in VR keep their copy of VRChat's camera panel in place, with better two-hand hand-over.

## 3D pictures and worlds
- A 3D capture stays in VRChat's world when you walk or turn, also with an N4N0 avatar's world anchor.
- Captures open small by default; "Around me" holds for the capture you chose it on.
- After a 3D picture, a card offers Share with friends and Share publicly; nothing is published without your press.
- 3D worlds: "Join", "Join an instance", "Create an instance" and "Invite me" on every row.
- The "No 3D picture of this world yet" card waits until you have arrived and no longer vanishes under your finger.

## Assistant and speech
- The assistant answers "who's online" and "where am I" at once, and knows your history (favourite map, play time, avatars worn) from this PC.
- Answers about friends, invites and your account no longer show on your avatar's panel.
- Your file and folder paths are no longer sent to Orbiters when you ask about pictures, captures or projects.
- Speech to text loads when you open Ask or the VR menu, so the first sentence is quick.

## Accounts and VRChat
- With VRCX or VRCNext running and no VRChat sign-in, friends show live with their pictures; "Use my VRCX sign-in" is available in Settings.
- Friends can be found by name, online or not, and a Request invite button appears for friends in private instances.
- Choosing a world or accepting an invite, then pressing Play, now takes you there instead of your home world; joins are checked and retried.
- New instances (Friends+, Friends, Invite) now take you into the instance.
- Unity projects: packages wait while Unity opens, a stuck editor can be closed and reopened by your press, and "Update & upload" no longer hangs.
- Now playing finds a YouTube video in your browser and a browser's sound when paused.

## Memory and performance
- Less memory: about a quarter less on Home, 3D views close after a minute, and the Footprint card counts as Task Manager does.
- The SteamVR overlay no longer grows about 200 MB each time VRChat's camera opens.
- Live translation and the speech model give memory back sooner; idle, the app stays under 400 MB.
- Translations over the world now follow their text when you look around.

## Fixes
- A key or mouse release is no longer kept from VRChat when VRChat had received the press.
- No more repeated warnings and refused call-event requests for unlinked accounts or while VRChat starts.

## Orbiters messages and calls
- When you and a VRChat friend both run N4N0 signed in to Orbiters, text messages in Social go through Orbiters by themselves: nothing to switch on. The text is encrypted between the two apps.
- A message sent while your friend's app is closed arrives when it starts. Every message has Report; muting a friend drops their messages.
- In a Social conversation, Call is greyed for a friend who doesn't use Orbiters - N4N0, and says why.

## Home and Social
- Boops: a dismissed boop stays dismissed after a restart, "Dismiss all" has Undo, and each boop shows how long ago it came.
- Your own row: the status opens a menu to change your VRChat status and its text; on your own profile, click your bio to edit it in place.
- An open window keeps the mouse wheel, and the profile window's corners are rounded.
- Social in the overlay: a search field at the top of the friends column, friends sorted as in the desktop window, and one list that scrolls to the end.
- Creating a Friends+, Friends or Invite instance while VRChat runs sends you an invite to it at once; Home's Where becomes "Invite me there" or "Join there".

## Translation
- "Where translations show": in the world, or a hand-held frame you look through. A Translate tile beside VRChat's camera translates what its picture shows.
- In VR, translations placed in the world hold N4N0's anchor on the avatar instead of drifting with the sticks.
- In desktop mode, labels no longer stay stuck over the world after VRChat's menu closes, and no longer blink.
- The On button shows each stage and says what to do when something is missing; the first translation comes about 2 s sooner.

## 3D pictures and VR tools
- A 0 / 3 / 5 / 10 s timer on every 3D picture button, with a countdown readable from the lens side.
- The camera's drift correction now runs without waiting for VRChat's Auto Level switch, and tools that stayed invisible until a restart come back by themselves.
- The standalone VR menu can be grabbed, moved and left where you want it.
- In desktop mode, the corner card stays on screen and clickable while a menu is open; Left Alt + a number presses its buttons.

## Signing in, updates and setup
- Updates now come on two channels, Nightly and Stable; Settings › Updates chooses.
- "Sign in to VRChat" always opens the form in the app; "Sign in to Orbiters" always opens the browser. Cards say what is missing instead of hiding.
- The linked VRChat accounts card no longer asks someone who is signed in to sign in again.
- The setup is one file that also updates and uninstalls. An older install inside a Creator Companion or ALCOM folder updates in place.
- The VRChat bridge for AI agents is no longer part of the app; members with access get it from Orbiters as a signed add-on.
