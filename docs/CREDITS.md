# Standing on other people's work

Almost every hard-won thing in this application was learned somewhere first.
Some of it is a licence obligation to say so; the rest is just true.

**Data this project uses**

- **[OBDb](https://github.com/OBDb)**: a community documenting the diagnostic
  parameters, scalings and codes that vehicles answer to, across roughly 740
  makes and models. The bundled signalset comes from there and is used under
  **CC BY-SA 4.0**; see
  [`vehicle-profiles/catalog/obdb/ATTRIBUTION.md`](../vehicle-profiles/catalog/obdb/ATTRIBUTION.md).
  It is what lets this app ask a vehicle a question nobody here had to reverse
  engineer.
- **[NHTSA vPIC](https://vpic.nhtsa.dot.gov/)**: the US government's free VIN
  decoder. Its recall service supplies the recalls for a model.

**Drawn with**

- **[three.js](https://threejs.org/)** (MIT): the vehicle that turns on the
  screen. The shapes are this project's own, built from numbers rather than
  loaded from anybody's model.

**Behaviour learned by reading, and reimplemented independently**

These are GPL and this project is MIT/Apache, so no code was taken from either.
What was taken is knowledge of how ELM327 adapters and vehicles actually behave
(facts about hardware, not anybody's expression) and the difference matters
enough to say plainly.

- **[python-OBD](https://github.com/Ircama/python-OBD)** (Ircama's maintained
  fork, and [Brendan Whitfield's](https://github.com/brendan-w/python-OBD)
  original): checking the socket is powered before sweeping protocols, a
  faster way to find an adapter's line speed, and the standard's numbering of
  a car's self-tests, which this project had wrong.
- **[AndrOBD](https://github.com/fr3ts0n/AndrOBD)** by fr3ts0n: years of field
  knowledge about what real adapters do when they misbehave. Which error
  strings actually appear, that `NABLETO` is a truncated `UNABLE TO CONNECT`,
  that a warm start recovers where a full reset is overkill, and that a
  response timeout is worth learning rather than assuming.

**Ideas and architecture**

- **[odxtools](https://github.com/mercedes-benz/odxtools)** (Mercedes-Benz):
  separating a reusable data definition from the parameters that reference it.
- **[EcuBus-Pro](https://github.com/ecubus/EcuBus-Pro)**: what a serious
  automotive diagnostic application looks like when protocol, hardware,
  database and interface are kept apart.
- **[opendbc](https://github.com/commaai/opendbc)** (comma.ai): identifying a
  vehicle from what its ECUs report, rather than asking someone to pick from a
  list.
- **[FORScan](https://forscan.org)** and the community around it, whose
  documentation of Ford as-built configuration is why the block↔identifier
  correspondence was worth going looking for at all.
- **[automotive_diag](https://crates.io/crates/automotive_diag)**: a
  permissively-licensed Rust home for the diagnostic tables this project
  currently hand-writes.
- **rwd-xray**: a public description of Honda's RWD package format, which the
  read-only header reader follows.
