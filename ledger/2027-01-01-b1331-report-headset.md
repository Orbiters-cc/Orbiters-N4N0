# 2027-01-01, batch 1331: error reports name the headset and the controllers

Branch `b1331/report-headset`, on 0.3.20-nightly.13. The owner's "yes": by model, never a serial number.

| # | Asked | What there is now | Status |
|---|---|---|---|
| 1 | Model and maker of the headset, model of both controllers | In a report made while SteamVR runs, as SteamVR names them. Read when a device comes or goes, from a connection N4N0 has anyway; nothing is started or asked on a clock for it | released in 0.3.20-nightly.14 |
| 2 | The chain, when it is known | Steam Link, Virtual Desktop, Meta Link, ALVR, Pico Connect, Windows Mixed Reality or SteamVR tracking. Left out when SteamVR does not tell Meta Link from Virtual Desktop | released in 0.3.20-nightly.14 |
| 3 | No serial number, name or path can slip through | A word goes only if it is a known maker's or model's, or a short number right after one. Any other is "?", and a name without a known word is "other". Checked when it is read and again before it is sent. The serial number is never read for it | released in 0.3.20-nightly.14 |
| 4 | No new question, no new switch | It goes with the error reports' own | released in 0.3.20-nightly.14 |
| 5 | The texts say it | "What is sent?" and Settings in every language, the README's row, `docs/diagnostics.md` | released in 0.3.20-nightly.14 |
| 6 | The server and the admin's Issues page | The server of today keeps it. A branch there keeps it also in a very long report, and shows the headset under the version | prepared, not released |
| 7 | The privacy notice | The same sentence, in its 8 languages, on top of the notice that waits since 2026-12-30 | prepared, not released |

Not seen: a real headset's words through this. A new headset shows as "?" or "other" until its name is added to the list.
A crash of the app's own service is reported at its next start, without the headset. What a person writes in Report a problem goes without it too.
