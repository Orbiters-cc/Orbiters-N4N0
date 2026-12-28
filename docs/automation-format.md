# How automations are written down

A flow made today must do the same in every later version, and one made in a later version must never be misread by an older one. That holds for the flows kept on a computer and for those that travel.

`crates/orbiters-n4n0-core/src/flows/form.rs` reads and writes them; `samples/flows/kind-N.json` beside it holds samples of every block since the first released one, with what each does.

## The rules

1. **What a released block does never changes.** Not what it does, not what a value means, not what a missing value means. A block that is to do something else is a new version of it.
2. **Every value is written**, those left as they were included. A new default then changes nothing already written. No `skip_serializing_if` on a block.
3. **A block that is not wholly known is kept exactly as it came** (`Step::Later` and its like): its name, its version, one value or one field is enough. It is shown, written back, never run, and neither is the flow around it.
4. **What a block costs, whether others see it, whether it asks first** is decided by the program that runs it, never by what is written.
5. **Reading ends**, whatever is in the file: 512 KB and 48 levels at most.

A flow says in `kind` which number of the language it needs (`Flow::needs`). A program that knows a lower one keeps the flow and does not run it.

## A new block in five steps

1. Add the variant to `Start`, `Step`, or `Condition`/`Clock`/`More` in `flows.rs`. If its kind of flow was already released, raise `KIND` and let `Flow::needs` return it for the block.
2. Add its line to `BLOCKS` in `flows/form.rs` (version 1, its kind), and the first version of the app with that kind to `RELEASED`.
3. Add a sample to `samples/flows/kind-N.json`: the flow, what happens (`when`), how things are then (`now`). No `does` yet. Made-up people and worlds only. One that must start nothing says `"starts": false`.
4. Run `ORBITERS_NEW_SAMPLES=1 cargo test -p orbiters-n4n0-core what_was_ever_written`: it writes what the new samples do. Read it: is that what the block should do, for ever?
5. Run the tests again without it. From its release on, that sample is never edited.

## Changing what a block does

Add a variant named after it with the version (`Tell2`, written `tell_2` by serde), and a line in `BLOCKS` with the same name and version 2: it is stored as `"do": "tell", "v": 2`. The page offers the new one; the old one stays, with its samples, and goes on doing what it did. A new field on a released block is such a change too.

## A person's own blocks

`group` (kind 8) holds the blocks it is made of, written in full, with the id and the name they have as one: `{"do": "group", "v": 1, "id": …, "name": …, "steps": […]}`. A flow with one runs from what it holds itself, whatever became of the person's list of them (`flows/mine.rs`), and an older program keeps the flow whole and does not run it. The list is kept beside the flows; a change there is written into every flow that holds the id, all of them or none.

In a `.automation` file the blocks stand once in `groups`, and each place in a flow has the id alone. Reading puts them back; a group that asks for values where it is used (`blanks`) is one of a later version, and is kept as rule 3 says.

## What is someone's own in a `.automation` file

A friend, an avatar, a saved state, a Discord channel and the like stand in a file only as blanks it declares (`flows/document.rs`, `parts` and `Of`). An id there that is no blank of the file's, or one of another kind, is not believed, and neither is the name beside it: reading makes it an open blank of our own, called what it is, and the flow cannot be turned on until the person chose. The cards of the store go by the same rule. A new block that holds something of the person's names it in `parts`, and its sample is then tested for this too.

## A sound of one's own

`sound_file` (kind 10) holds `sound`: the name the sound is kept by on that computer (32 digits and `.wav`, made of the sound itself) and the name of the file it came from. The file is decoded once, when it is chosen; its first minute is kept as a WAV beside the app's data (`own_sounds.rs` of the desktop app), so the flow goes on when the file is moved. It plays by the rules of N4N0's own sounds: their volume, quiet when they are.

The sound itself is never in a `.automation` file nor on the store: it is a blank (`Of::Sound`, `sound`) that whoever adds the automation fills with a file of theirs. A flow whose sound is not on the computer it runs on says so and stops there.

A `wait` takes any number of seconds from 1 to 3600, and an avatar any whole `avtr_` ID: what the page offers is not all that may be written.

## What a flow feels

Kind 9 (`flows/feels.rs`, measured by `senses.rs`): starts `frames`, `ping`, `freeze`, `silent`, `dropped`, `pose`, `said`; checks `frames`, `ping`, `silent`, `pose`.

- `frames` and `ping` hold a `side` (`under`, `over`), a `limit` (frames a second, or milliseconds there and back) and `seconds`. A start happens once, when the number has stayed past the limit that long, and again only after it went back past it by a margin (`senses.rs`). The margin is part of what the block does: another one is a new version.
- What is not known (VRChat closed, frames that Windows does not let be counted, an avatar that says nothing) is neither yes nor no: the flow does not act, and does not take its "otherwise".
- A `pose` is what the avatar's menu put it in, as its parameters say; how the person stands in VR is never known.
- `said` opens the microphone while its flow is on. Such a flow never comes on by itself: not when it arrives, not when it is brought from a file; its "Turn on" is a press of the person's, beside the microphone's name.
