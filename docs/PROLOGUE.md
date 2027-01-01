# The prologue: "An ordinary day"

People here fight monsters and still live. They queue for coffee, complain about the tram and argue about football
while a guard outside reloads. The player should like this day before it is taken away.

Every step has a cinematic moment, one clear thing to do, and one tutorial card. A new skill is always taught just
before it is needed, in a safe version first when possible.

## Shape: a tight route, not an open map

The prologue is a **guided corridor in the style of classic survival horror**: one main way forward, small dense rooms
and lanes, short side rooms worth a look, doors that close behind the player. The open city and its villages open up
**after** the prologue. Until then they are a living backdrop seen through windows, fences and gaps.

- Own level: `stage2_last_shift.ron`, about 250-300 m of route. The full city stays in `stage2_edgewall_city.ron` for later.
- Nothing blocks the way with an invisible wall. A tram across the road, a crowd, a locked grille, fire, a guard's cordon.
- No long empty stretch: something to see, hear or do every 5-8 seconds of walking.
- Rhythm: tight, then open for a breath, then tight again. Safe rooms between dangers, with warm light and a person or a story.
- Shortcuts and looking back: twice the player sees a place they were in before, now changed by the attack.
- Every room tells a small story of its owner without words.

| Part | Space | Steps |
|---|---|---|
| A | Café hall and terrace, facing the square | 0-4 |
| B | Kitchen, storeroom, back door | 5 |
| C | Back yard between blocks: bins, laundry, a parked van | 6 |
| D | Stairwell and one ground-floor flat, somebody's dinner still warm (**safe room**) | rest, story, supplies |
| E | Service passage and a laundry room | 7 |
| F | Narrow lane with the lamp oil | 8, 9 |
| G | Tram street: a stopped tram to run through, fences breaking | 10 |
| H | Checkpoint gate, tents, the Threshold | 11, 12 |

## Length: 15 minutes on a first play

The earlier version took 3 minutes. Target: **15 minutes for a first-time player**. Measured with bots: 14.9 min at a
first player's pace (reading 200 words a minute), about 3.6 min for someone who knows every step and skips the texts.
Check with `uniquecore story-bot games/unquenched/worlds/stage2_last_shift.ron --pace first-time`. The time comes from things to do, not from longer corridors, slower
walking, waiting timers or repeated fights. Route about 450-550 m including the part walked twice.

| Part | Minutes | What fills it |
|---|---|---|
| A. Café and terrace | 3:00 | Look around, 4 short talks with a choice, find the friend's lost tram pass, help the barista, the tiny monster, the Rift |
| B. Kitchen and storeroom | 1:15 | Barricade the door, find a way through, the back door needs a fuse for its lock |
| C. Back yard | 1:30 | First real hiding, two ways round, a trapped neighbour who can be helped |
| D. House: stairwell and two floors | 3:30 | **Hub.** Safe room, a locked door with a key in another flat, a power puzzle, notes, something moving upstairs |
| E. Service passage and laundry | 1:45 | Bell lure, machines as noise cover, the Stalker passes outside |
| F. Oil lane | 1:30 | Find 2 of 3 parts for the trap, choose where to set it, spring it |
| G. Tram street and tram | 1:15 | Chase in three beats with one short breath |
| H. Checkpoint | 1:15 | The Tailors, quarantine choice, the Threshold |

- **Hub and loop:** the house is entered twice. The second time the lights are out and something has been inside.
- **Puzzles:** two small ones (fuse and power, key and lock), solved by looking, each with a spoken hint after 45 s and a clear one after 90 s.
- **Optional:** 8-10 notes, 3 people to help, supplies that make later parts easier. Helped people appear again at the checkpoint.
- **Small inventory:** key, fuse, oil can, cloth, bells, bandage. Shown simply, no management screen.
- **Quiet moments stay quiet:** at least three stretches of 20-30 s where nothing attacks and the player listens.

## Place

**Café «Остання зміна» / "Last Shift"**, on the south edge of Siren Square, with a big window and a terrace that look
straight at the siren mast. The Rift opens about **50 m** from the hero's table, in full view.

## Steps

| # | Step | What the player sees | What the player learns |
|---|---|---|---|
| 0 | **City wakes up** (cinematic, about 15 s) | Bright day. The Wall, a tram stop, people walking, two guards dragging a dead Drone away while a woman steps round it with her shopping. The camera glides through the café window to the hero's table | Nothing. Watch |
| 1 | **Coffee** | The hero sits. The barista and a friend at the table chat; other guests eat, read, laugh | Look with the mouse. **E**: drink, talk, answer with 1-4 |
| 2 | **A small one** | A tiny Drone creeps onto the terrace. Nobody panics. The barista sighs and hands over a broom | Hold **Q** to observe, **LMB** to strike. A safe first kill; guests clap or grumble |
| 3 | **Up and about** | The friend asks to bring something from the terrace. People to talk to | Walk (**WASD**), the goal compass |
| 4 | **The Rift** (cinematic, about 10 s) | Cups tremble. Birds go quiet. The light turns grey. The air tears open 50 m away. Sirens. Small monsters pour out, then something tall steps through and looks at the café | Nothing. Fear |
| 5 | **Run** | The crowd runs. Guards hold the line and lose. The way out is the café's back door | **Shift** to sprint |
| 6 | **Hide** | Small ones search the back yard, sniffing. They pass close by | **Ctrl** to crouch, **L** to put out the lantern, stay in shadow |
| 7 | **Lure** | Two block the lane | **F** to throw a bell. They turn to the noise |
| 8 | **A little trap** | A narrow lane, a can of lamp oil and a rope. The pack is coming | **E** to pick up the can, **E** to pour it, step back, bell to lure, then light it. The small ones burn |
| 9 | **The strong one** (short cinematic) | The Stalker walks through the fire. It is only slowed down | Some things you cannot beat yet. Run |
| 10 | **Chase** | Fences break, a tram blocks the road, the checkpoint light is ahead | Everything together: sprint, corners, hiding |
| 11 | **The Tailors** (cinematic, about 8 s) | The gate opens. Three figures walk out past the hero. Needle and shears | Relief |
| 12 | **Quarantine** | Tents, the medic, what the Contagion is, the Threshold | Choices, the Abyss |

## Monsters

- **Low rank, small:** five to seven Drones of different sizes come out in a loose pack. One is a nuisance, three are deadly.
- **Strong one:** the Stalker. It cannot be killed in the prologue.

## Rules for cinematic moments

- The simulation owns the shots, so replays stay exact. Holding **Space** skips any of them.
- Black bars slide in and out. No cut takes control away in the middle of danger without the danger standing still too.
- Real camera language: one idea per shot, slow push-ins, no spinning.
- When a tutorial card appears during danger, time slows down until the player acts or about 4 seconds pass.
- Each card shows once, in both languages, with the key drawn large, and disappears as soon as the player does it.

## Light

- **Before the Rift:** clear, bright, soft shadows, light café windows. Still graphic-novel grey, not colourful.
- **From the Rift on:** the sky darkens within a few seconds to the grim look. Ember orange means danger again.
