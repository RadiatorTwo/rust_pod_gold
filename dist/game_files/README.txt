Put an image of your POD Gold CD next to rust_pod_gold.exe (Linux:
rust_pod_gold) or into this folder: the .cue sheet with its .bin file(s).
The music is the CD's audio track, so keep the .cue next to the .bin.
An .iso, .img or .mdf works for the game's files, but has no music, and
without a .cue the game stops with "Problem with SoundDriver initialization".

You can also copy the contents of the CD (or your installed POD folder) into
this folder; the .cue and .bin still have to be here or next to the program.

At its next start rust_pod_gold finds the game, checks that it is a version
this port knows, and sets it up here:

  POD\            WPOD3DFX.EXE and DATA (with the videos), your settings
                  (POD\WINDOWS\UbiSoft\Ubi.ini) and saved games

From a CD image these are taken out; the image stays where it is.
Nothing in this folder is ever deleted: remove other copies yourself once
the game runs.

Settings (window, resolution, VSync, frame rate, language): press F10.
