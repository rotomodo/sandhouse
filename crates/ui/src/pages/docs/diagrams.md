A diagrams space holds drawings made of boxes and arrows: flowcharts, process maps, architecture sketches, mind maps. Everyone on the board can draw on the same diagram at once.

## Draw

Click a shape in the toolbar to drop it in the middle of the view, or drag it to where you want it. Double-clicking an empty spot adds a rounded box there.

| Shape (key) | Usually means |
|---|---|
| Rectangle (R) | a step, or a part of a system |
| Rounded rectangle | a step or a screen |
| Ellipse (O) | a start, an end, or a person |
| Decision (D) | a question with more than one answer |
| Input / output | something going in or out |
| Database | somewhere data is kept |
| Sticky note (N) | a comment |
| Text (T) | a label or a title |

Double-click a shape to type in it. **Select** (V) moves and resizes shapes.

## Move around

Drag an empty spot to move around the canvas (on a touch screen, drag with one finger). Scrolling moves it too, and Ctrl+scroll (or a pinch on a trackpad) zooms. Holding Space, or dragging with the middle mouse button, moves the canvas even over shapes.

To select several things at once, hold **Shift** (or **Ctrl**, **⌘** on a Mac) and drag across them, or Shift-click them one by one. Ctrl+A selects everything, and clicking an empty spot clears the selection.

## Connect

Use the **Arrow** tool (L) and drag from one shape to another; it goes back to **Select** after each arrow, so the next drag moves shapes again. You can also select a shape and drag one of its blue arrows to the next shape. Arrows stay attached when you move the shapes.

Select an arrow to change how it looks: **Elbow**, **Curved** or **Straight** lines, **Dashed**, and arrowheads at the end, at both ends, or none. Double-click an arrow to label it ("yes", "sends invoice").

A selected elbow or curved arrow has a filled handle in its middle. Drag it to bend the curve, or to move an elbow's middle section; drag it back to the middle to undo the bend. When two arrows run between the same shapes, one each way, bend them apart so they don't sit on top of each other.

## Style and arrange

With shapes selected, set their **Fill**, the colour of their **Line and text**, the text size (S, M or L) and **Bold**. **Bring to front** and **Send to back** change which shape is on top. **Duplicate** (Ctrl+D), **Delete** (Del), **Undo** (Ctrl+Z) and **Redo** (Ctrl+Shift+Z) work as you'd expect. Zoom with Ctrl+plus and minus, or **Fit to screen**.

The diagram's **⋯** menu has **Rename**, **Duplicate**, **Download as SVG** and **Move to trash**. In the space's list, hover over a diagram for its **⋯**, or right-click it (all but **Download as SVG**, which needs the diagram open).

## Share it

Make the diagrams space public (**⋯ → Visibility → Public**, see [[Spaces]]) and anyone with the link can see its diagrams. To show a diagram inside a page, type **/embed** there and pick it: the page shows the drawing as it is now, and clicking its title opens it.

## Drawing together

Diagrams save as you go. Other people's changes merge in every few seconds, and the diagram tells you when it's **Updated with others' changes**. Diagrams don't keep a history of earlier versions, so use **Duplicate** before big changes you might want to undo.

## Ask an assistant about a diagram

A connected AI assistant can read a diagram and answer questions about it, like "what happens if a payment is declined?" or "what writes to the orders database?". It follows the arrows and tells you which shapes it went through. If the diagram doesn't show something, it says so rather than guessing.

Ask it to **review** a diagram and it looks for:

- shapes nothing connects to, and steps that lead nowhere
- decisions with only one answer, or answers without labels
- arrows that aren't attached at one end
- shapes on top of each other
- for a system or a process, gaps the diagram shows, like a missing failure path

With write access, it can draw a new diagram or change one. If someone saves while it's working, its save is refused, so it reads the diagram again first and doesn't undo their work. See [[Connect an AI assistant]].
