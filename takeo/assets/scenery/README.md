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

## Mountains

### alpine-lake

Alpine lake. Prompt:

> Breathtaking desktop-wallpaper landscape photograph: a serene alpine lake at first light, mirror-still water reflecting jagged snow-dusted granite peaks, soft pink and apricot alpenglow on the summits, thin layers of blue mist over a dark pine shoreline, vast clean gradient sky. Wide aerial-like vantage, calm uncluttered composition with large smooth areas, crisp medium-format detail, natural elegant color grading, deep depth of field. No people, no buildings, no text, no logos, no watermark.

### golden-ridges

Golden ridges. Prompt:

> Breathtaking desktop-wallpaper landscape photograph: endless layered mountain ridgelines receding into golden haze at sunset, each ridge a softer tone of amber, rose and dusty violet, low sun just out of frame, light rays grazing the slopes. Telephoto compression, calm minimal composition with large smooth gradients, crisp detail in the nearest ridge, elegant natural color grading. No people, no buildings, no text, no logos, no watermark.

### blue-hour-peaks

Blue hour peaks. Prompt:

> Breathtaking desktop-wallpaper landscape photograph: sharp snow-covered peaks at blue hour, deep cobalt and indigo sky fading to a thin band of warm magenta at the horizon, fresh untouched snowfields in the foreground with soft wind-carved curves, one bright planet in the clear sky. Wide composition, large clean areas, crisp medium-format detail, cold elegant color grading. No people, no buildings, no text, no logos, no watermark.

### misty-valley

Misty valley. Prompt:

> Breathtaking desktop-wallpaper aerial landscape photograph: a vast green valley at dawn filled with flowing rivers of white mist, dark forested hills emerging like islands, a winding river catching pale gold light, soft teal shadows. High vantage point, serene uncluttered composition, crisp detail, natural elegant color grading. No people, no buildings, no roads, no text, no logos, no watermark.

## Water

### turquoise-cove

Turquoise cove. Prompt:

> Breathtaking desktop-wallpaper landscape photograph: a secluded cove of brilliant turquoise water between tall pale limestone cliffs, seen from above at golden hour, gentle waves drawing white lace on a curved sand beach, deep blue open sea beyond, clear sky. Clean composition with large smooth areas of water, crisp detail, luminous elegant color grading. No people, no boats, no buildings, no text, no logos, no watermark.

### lagoon

Lagoon. Prompt:

> Breathtaking desktop-wallpaper aerial top-down photograph: a tropical lagoon from high above, organic swirls of white sandbanks dissolving into aquamarine, mint and deep sapphire water, abstract flowing shapes made by the tide, no horizon. Minimal graphic composition, very smooth gradients, crisp sand ripples, fresh elegant color grading. No people, no boats, no buildings, no text, no logos, no watermark.

### fjord

Fjord. Prompt:

> Breathtaking desktop-wallpaper landscape photograph: a deep northern fjord seen from a high ledge, steep green and slate cliffs dropping into still dark-emerald water, distant waterfalls as thin white threads, soft clouds breaking to let one shaft of light onto the water. Majestic scale, calm composition, crisp detail, moody elegant color grading. No people, no boats, no buildings, no text, no logos, no watermark.

### black-beach

Black beach. Prompt:

> Breathtaking desktop-wallpaper long-exposure landscape photograph: a black volcanic sand beach at dusk, silky white surf receding over glossy dark sand that mirrors a lilac and peach sky, two slender basalt sea stacks far on the horizon in light fog. Minimal composition with large smooth areas, crisp detail, refined muted color grading. No people, no buildings, no text, no logos, no watermark.

## Desert

### dunes

Dunes. Prompt:

> Breathtaking desktop-wallpaper landscape photograph: vast sculpted sand dunes at last light, one long razor-sharp crest sweeping in an S-curve across the frame, glowing apricot on the lit side and deep violet-blue in shadow, fine wind ripples, smooth gradient sky from peach to indigo. Minimal elegant composition, large clean areas, crisp medium-format detail. No people, no animals, no footprints, no text, no logos, no watermark.

### red-canyon

Red canyon. Prompt:

> Breathtaking desktop-wallpaper landscape photograph: an immense red-rock canyon at sunrise, tiers of terracotta, coral and plum stone fading into blue haze, warm side light carving every layer, a slender river glinting far below, clean pastel sky. Epic scale, balanced composition, crisp detail, rich elegant color grading. No people, no buildings, no text, no logos, no watermark.

### salt-mirror

Salt mirror. Prompt:

> Breathtaking desktop-wallpaper landscape photograph: an endless salt flat covered by a thin film of water that perfectly mirrors a sky of soft cotton clouds in pink, lavender and pale blue at twilight, low distant hills forming a fine line at the horizon exactly between sky and reflection. Dreamlike symmetry, ultra minimal, very smooth gradients, crisp detail. No people, no vehicles, no text, no logos, no watermark.

## Sky

### aurora

Northern lights. Prompt:

> Breathtaking desktop-wallpaper night landscape photograph: broad ribbons of emerald and violet aurora curving across a star-filled sky above a frozen lake and low snowy mountains, the glow softly reflected on clear blue ice. Sweeping elegant composition, deep clean darks, smooth luminous gradients, crisp stars. No people, no cabins, no text, no logos, no watermark.

### milky-way

Milky Way. Prompt:

> Breathtaking desktop-wallpaper night landscape photograph: the Milky Way arching over a silent high desert with smooth rock formations in silhouette, deep navy and purple sky with a faint warm airglow at the horizon, thousands of crisp natural stars, dust lanes in subtle rose and gold. Clean composition, deep tones, elegant color grading. No people, no tents, no text, no logos, no watermark.

### sea-of-clouds

Sea of clouds. Prompt:

> Breathtaking desktop-wallpaper landscape photograph from a summit above the weather: an infinite sea of soft white clouds at sunrise, a few dark mountain tops piercing through, warm golden light skimming the cloud surface with cool blue shadows, clear graduated sky. Airy minimal composition, large smooth areas, crisp detail, luminous elegant color grading. No people, no aircraft, no text, no logos, no watermark.

### pastel-clouds

Pastel clouds. Prompt:

> Breathtaking desktop-wallpaper sky photograph: only sky, towering soft cumulus clouds lit in pastel peach, cream, blush pink and powder blue at early evening, gentle depth between cloud layers, very light and airy, no ground visible. Minimal, painterly softness yet photographic, extremely smooth gradients. No birds, no aircraft, no text, no logos, no watermark.

## Green

### forest-light

Forest light. Prompt:

> Breathtaking desktop-wallpaper landscape photograph: a cathedral-like forest of giant ancient trees at morning, soft beams of sunlight falling through light fog, lush ferns covering the floor, deep greens with warm golden highlights. Calm symmetrical depth, crisp detail, natural elegant color grading. No people, no path, no animals, no text, no logos, no watermark.

### rolling-hills

Rolling hills. Prompt:

> Breathtaking desktop-wallpaper landscape photograph: smooth rolling green hills like folded velvet at early morning, low sun drawing long soft shadows, one lone round tree on a distant crest, thin mist in the hollows, clear pale-blue to cream sky. Telephoto, minimal composition with sweeping curves, crisp detail, fresh elegant color grading. No people, no buildings, no text, no logos, no watermark.

### wildflowers

Wildflowers. Prompt:

> Breathtaking desktop-wallpaper landscape photograph: a high mountain meadow carpeted with lupines and wildflowers in violet, pink and white at golden hour, soft-focus flowers near the lower edge, distant hazy blue mountains, warm glowing sky. Wide open composition, gentle depth of field, crisp mid-ground, romantic elegant color grading. No people, no buildings, no text, no logos, no watermark.

## Abstract

### silk-coral

Coral silk. Prompt:

> Elegant abstract desktop wallpaper: large flowing folds of luminous silk-like light in coral orange, soft peach and deep indigo, sweeping diagonal waves with very smooth gradients, subtle glassy highlights along the edges, generous dark indigo negative space. Premium, minimal, soft depth, no hard texture, no banding. No text, no logos, no watermark.

### silk-ocean

Ocean silk. Prompt:

> Elegant abstract desktop wallpaper: broad overlapping translucent ribbons in ocean blue, azure and pale aqua rising from the lower edge like slow waves, soft inner glow, very smooth gradients on a deep navy background, subtle glass-like refraction where the ribbons overlap. Premium, minimal, calm. No text, no logos, no watermark.

### violet-bloom

Violet bloom. Prompt:

> Elegant abstract desktop wallpaper: soft sculptural petals of light in violet, magenta and lilac unfolding from the right side, velvety gradients, delicate rim light, smooth transition to a dark plum background on the left. Premium, minimal, sensual depth, no hard texture, no banding. No text, no logos, no watermark.

### silk-emerald

Emerald silk. Prompt:

> Elegant abstract desktop wallpaper: gently curved layered sheets in emerald, jade and deep teal with thin luminous mint edges, arranged like smooth hills seen from the side, soft shadows between layers, very smooth gradients, dark teal upper background. Premium, minimal, calm. No text, no logos, no watermark.

### glass-night

Glass at night. Prompt:

> Elegant abstract desktop wallpaper: large smooth curved forms of dark smoked glass on a near-black background, faint reflections in midnight blue and graphite, a single thin line of cool light tracing one curve, extremely minimal and sober, very smooth gradients with no banding. Premium, quiet. No text, no logos, no watermark.

### soft-dawn

Soft dawn. Prompt:

> Elegant abstract desktop wallpaper: airy bright composition of wide soft waves of light in ivory, pale peach, blush and a hint of sky blue, like sunlight through sheer fabric, extremely smooth gradients, delicate translucent layers, lots of clean light space. Premium, minimal, fresh. No text, no logos, no watermark.
