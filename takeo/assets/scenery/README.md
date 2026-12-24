# Landscapes

The backgrounds that come with Takeo. They were made for it with a generative image service: no wallpaper or
photograph of someone else was copied.

| File | Use |
|---|---|
| `<slug>.webp` | The picture, 3840×2160, drawn behind the recording |
| `thumbs/<slug>.jpg` | The same at 640×360: the gallery, the covers of the projects, and the first instant of the preview |

To add one:

1. put the raw picture, at least 3840×2160 and named `<slug>.png`, in a folder outside the repository, and run
   `python3 assets/scenery/build.py <folder>`;
2. add its line to `ALL`, in `crates/takeo-scenery/src/lib.rs`, next to those of its category;
3. write below where it came from.

`cargo test -p takeo-scenery` checks the files. The projects keep the slug, so it does not change.

Around a recording only the edges are seen: choose pictures that are beautiful there too, and calm enough not to
compete with the lesson.

**The files that are here now are stand-ins drawn by a script, until the pictures arrive.**

## Mountains

### alpine-lake

Alpine lake. Prompt: to be written here.

### golden-ridges

Golden ridges. Prompt: to be written here.

### blue-hour-peaks

Blue hour peaks. Prompt: to be written here.

### misty-valley

Misty valley. Prompt: to be written here.

## Water

### turquoise-cove

Turquoise cove. Prompt: to be written here.

### lagoon

Lagoon. Prompt: to be written here.

### fjord

Fjord. Prompt: to be written here.

### black-beach

Black beach. Prompt: to be written here.

## Desert

### dunes

Dunes. Prompt: to be written here.

### red-canyon

Red canyon. Prompt: to be written here.

### salt-mirror

Salt mirror. Prompt: to be written here.

## Sky

### aurora

Northern lights. Prompt: to be written here.

### milky-way

Milky Way. Prompt: to be written here.

### sea-of-clouds

Sea of clouds. Prompt: to be written here.

### pastel-clouds

Pastel clouds. Prompt: to be written here.

## Green

### forest-light

Forest light. Prompt: to be written here.

### rolling-hills

Rolling hills. Prompt: to be written here.

### wildflowers

Wildflowers. Prompt: to be written here.

## Abstract

### silk-coral

Coral silk. Prompt: to be written here.

### silk-ocean

Ocean silk. Prompt: to be written here.

### silk-violet

Violet silk. Prompt: to be written here.

### silk-emerald

Emerald silk. Prompt: to be written here.

### glass-night

Glass at night. Prompt: to be written here.

### soft-dawn

Soft dawn. Prompt: to be written here.
