# AGENTS.md

Rules that neither the code nor CI will tell you. For the rest, read
[README.md](README.md) and [docs/protocol.md](docs/protocol.md).

- **Never write to a real mouse.** Do not run `inzone` or `inzone-gui` with
  `--allow-write` unless `--fake` is there too. Hand the command to the
  maintainer, who runs it.
- **The fake mouse proves nothing about a real one.** It is built from
  `docs/protocol.md`, so a passing test shows that the code matches the doc. Do
  not call anything verified, or drop a "not checked on a real mouse" note,
  without a result from the maintainer's mouse.
- **Work out expected bytes by hand** from `docs/protocol.md`. Never paste what
  the encoder printed into a test, or change expected bytes just to make it pass.
- **Keep out of the repo:** Sony's code, images and firmware, and logs or
  backups from a real mouse, which hold the owner's profile names.
- **Write commits and pull requests in English.**

Corrected on something? First try to make it a check that can be run again. Add
a line here only if that cannot be done.
