# Design

How Packrat looks and moves. Tokens live in `input.css` and components in `src/`. Development builds show every component on the Debug page. The approach comes from `@reidmason/ui` in devkit, adapted for Dioxus and given Packrat's own colour and shapes.

## Idea

**Everything has its place.** Things sit in containers, and those sit in bigger ones. Screens are calm, solid, rounded shapes on a tinted page. When something changes, it moves to its new place instead of blinking there.

## Colour

- **Palettes.** People choose one in Account. Each `data-palette` block in `input.css` gives the page and neutrals, the primary, and the tint their own colours. Text and borders follow its `--theme-hue`, and status colours are the same in all of them.
- **Borrowed palettes.** Catppuccin Mocha and Dracula use their own published colours, status colours included. They have no light version, so they set `color-scheme: dark` and Account hides the light and dark choice.
- Crate (blue and label yellow) is the default. The others are Pine, Label, Blanket and Cardboard. Check a new one for contrast in light and dark, and add it to `Palette` in `theme.rs`.
- **Solid primary means "current" or "the main action".** Never use it as decoration, and use one main action per view.
- **Tone separates surfaces.** `background` is the page, `card` sits on it, `well` is set into either, and `popover` floats above. Cards and lists have no outline.
- **Edges are for controls.** Inputs and outline buttons use `input`. `border` only divides rows inside a surface.
- `tint` is for artwork and icon tiles, not for showing what is selected. It stays bright in dark mode, so what sits on it uses `tint-foreground`.
- Text on a status fill mixes the status colour into `foreground`, as `Tone` does.
- Each token is a `light-dark()` pair, so components never need a `dark:` class. The system decides unless `data-theme` is set.
- No gradients, glows or glass. The skeleton shimmer is the one exception.

## Shape

Bigger things are rounder, so a shape fits inside its container's corners.

| Radius | Use |
|---|---|
| full | Buttons, badges, navigation items, the current choice |
| `control`, 14px | Inputs, icon tiles |
| `well`, 20px | Areas set into a surface, alerts, search, menus |
| `card`, 24px | Cards, lists |
| `panel`, 28px | Navigation, dialogs |

The box is Packrat's motif: stacked boxes in empty states, and two boxes trading places while loading. It always means absence or waiting.

## Type

Geist throughout, 14px by default. Hierarchy comes from size, weight and tighter tracking on larger text. Page titles are 28px, card titles 16px. Text inputs are 16px on small screens, so iOS doesn't zoom in.

## Motion

Motion shows where something went or came from. Everything settles on `ease-flow`, without a bounce.

| Motion | Duration | Use |
|---|---|---|
| Press | 150ms | Buttons shrink by 3%, and hover colours change |
| Stretch | 200ms leading edge, 380ms trailing | The current choice in navigation and segmented controls, switches |
| Overlay | 240ms in, 150ms out | Dialogs |
| Reveal | 300ms | Pages arriving, and errors opening and closing |
| Theme or palette change | 620ms | A circle opening from the chosen option |

- Animate both ways: whatever arrives with motion leaves with motion.
- Put motion behind `motion-safe:`. With reduced motion, changes are immediate and loading only fades.
- Cards, forms and tables don't move by themselves.

## Layout

- `Page` sets the width and spacing, and `PageHeader` holds the title and actions.
- From 768px, navigation is a floating sidebar. Below that, it floats along the bottom, within reach of a thumb.
- Controls are 40px high: 32px when small, 48px when large.
- An asset in a list is an `AssetList` row: its photo or a box, its name, then where it is.
- What's inside an asset is an `AssetTree`: the same rows, nested and open, each closing with the chevron before it.
- Drafts in the inbox are a list of separate rows, a small gap apart, because joined rows that tall read as one block.
- An asset's page leads with its photo, beside its name and details. `PhotoFrame` always shows the whole photo, never cropped, with its controls on it, and opens it larger in a `Lightbox`. Drafts use it too.
- Actions on a selection float above the page only while something is selected.
- Lists filter as the person types. Settings that save by themselves are a `Switch`. In a form with its own save button, they are a checkbox.
- Occasional tools, such as suggestions, are a small button that opens a `Dialog`, not a section of the page.
- A button that deletes is `Destructive`. Deleting anything asks first, in a `Dialog` that says what is lost.

## Words

- Say what something is, not how the interface works. If a control needs explaining, fix the control.
- Use the terms in `GLOSSARY.md`.
- An empty state says what belongs there and offers the way to add it.

## Accessibility

- Text needs a contrast of 4.5:1, and control edges 3:1, in light and dark.
- Every control uses `focus-ring`.
- Colour never carries meaning by itself, so pair it with text.
