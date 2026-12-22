---
title: Markdown catalog
description: A directory of markdown files with YAML frontmatter, in git. The catalog kind that supplies every part of the model.
---

# Markdown catalog

The markdown catalog is a directory of `.md` files. Each file has YAML frontmatter with a `kind:`
key, and the body is prose. The crate is `sutura-catalog-local`, and the catalog kind is
`markdown`. It is the only catalog that can supply every part of the model: models,
relationships, metrics, cubes and knowledge.

## When to use it

- Use it for single-player governance. One owner writes the model as files in the repository and
  reviews it in git like code. The [single player](../../examples/single-player.md) example and
  [Getting started](../../getting-started.md) use this catalog.

## Settings

This catalog reads only the [settings that every catalog has](../../integrations.md#catalog-settings).
It reads `name`, `version` and `dir`. It requires `data_dir`, but does not read it.

`sutura serve` reads all catalog entries again at the shortest `refresh_seconds` among them. The default is 900, and `0` is refused. See [Serving](../../serving.md).

`kind: markdown` is also the value when `kind` is absent. The built-in default is this entry:

```yaml
catalogs:
  - name: "model"
    kind: "markdown"
    dir: "catalog"
    data_dir: "data"
    version: "unversioned"
    refresh_seconds: 900
```

A relative `dir` resolves against the working directory of the process.

## The files

The reader walks `dir` recursively, in sorted order. It skips symbolic links. Each file has one of
these kinds: `model`, `relationship`, `metric`, `cube`, `glossary`, `caveat`, `not_defined`,
`example` or `declaration`. [Concepts](../../concepts.md) describes what each kind means. The
[single player catalog](https://github.com/telekom/sutura/tree/main/examples/single-player/catalog)
has one file of most kinds.

A metric document names its model with `model:`. A model document names its data system with
`source:`, and `sutura serve` refuses to start if no `sources.<alias>` entry has that name.

## Answer labels

An answer has a time-bucket column named `period`. A metric or a dimension named `period` would
make a second column of that name, so the reader refuses it:

```text
metric period is named period, which is the label the time bucket is projected under; declare an `answer_label:` to keep the name
```

To keep the name, declare `answer_label:` on the metric or on the dimension. A caller still asks
for the entry by its name. The answer column uses the label.

```markdown
---
kind: metric
name: period
answer_label: period_value
model: subscriptions
measure:
  simple: { aggregate: sum, column: mrr_cents }
time_column: month
grains: [month]
dimensions:
  - name: period
    column: contract_term
    answer_label: period_kind
audience: open
---

Recurring revenue in the month, in minor units.
```

The question `metrics: [period]` with `dimensions: [period]` gets this shape. The values are
examples:

```text
period_kind	period	period_value
annual	2026-06-01	51739
monthly	2026-06-01	32598
```

`period_kind` is the dimension `period`. `period` is the time bucket. `period_value` is the metric
`period`. An entry with no `answer_label:` answers under its name, as before.

A label follows the rules of a name: ASCII, at most 63 bytes, no leading digit. It must not be
`period` in any case. The reader refuses these clashes at load. A label is compared with case
folded, except where a rule says exact. An entry with no label answers under its name.

- Within one metric, two dimensions whose names fold together, whose labels fold together, or
  where the label of one spells the name of the other.
- A dimension whose label spells its metric's name or the label that metric declares, or whose name
  spells the label that metric declares.
- Two metrics whose names fold together, whatever their labels. Two metrics whose labels fold
  together. A metric label that spells another metric's name.
- One dimension name with two labels in the catalog. This one is exact: `region` labelled `area` in
  one metric and `Area` in another is refused, and `region` and `Region` labelled `area` and `zone`
  load.
- A label of a metric, or of one of its dimensions, that spells the name of a table that metric's
  declaration names: its model's table, a joined table, a ratio term's table or a shared calendar.
  A table that no declaration names is not checked, and neither is another metric's table. Whether
  a table named `period` loads is stated in the answer labels ADR.

The reader never compares two differently named dimensions of different metrics, so two of them
may share a label.

A cube measure takes no `answer_label:`, because its metric name is `<cube>_<measure>` and never
`period`. A cube dimension takes one, and every measure of the cube answers under it.

An Entropy semantic-model metric takes `answer_label` in its vendor extension (see the [Entropy page](entropy.md)). A DataHub metric takes its label from the structured property that the setting `answer_label_property` names, and a dimension of its metric document takes `answer_label` (see the [DataHub page](datahub.md)).

For an entry whose label differs from its name, the prompt writes ``Answered as `x` `` on its own
line under a metric and ``(answered as `x`)`` after a dimension name. The MCP catalog text writes
`answered as x`. The HTTP catalog body and the JSON half of the MCP result carry `answer_label`. An
entry with no label, or a label equal to its name, shows nothing extra. In a question,
`top: {by: period}` ranks by the time bucket, also when a metric is named `period`. The prompt says
so when a metric or dimension in the caller's view has that name, with case folded.

## Identity

The reader reads the files as the operating-system user of the sutura process. It uses no
credential. It loads the catalog without the caller's identity, so every caller gets the same
definitions.

## Size

One catalog holds at most 1000 documents and 16 MiB of text. The reader visits at most 10 000
directory entries. An empty directory is an error.
