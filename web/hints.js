// The hints: the pointer held on a button for two seconds opens a card beside it saying what the button does, when to
// use it and, where it is disabled, why. While the pointer is on a button with a hint, the browser's own tooltip (its
// `title`) is held back, so the two never lie over each other; the title is put back as the pointer leaves.
//
// HINTS: the first entry whose selector the button matches is its hint.
//   name  the card's heading (none: the button's own text)
//   what  what it does (none: its title, where the title tells the state it is in)
//   when  when to use it
//   off   shown while it is disabled: why, or true where its title says why ("Save: once a file is open")
// A new button needs an entry here: hints.test.mjs looks for one for each button of the page's sources.

export const HOLD_MS = 2000;

const undo = { what: 'Takes back the last step (Ctrl+Z).', when: 'A step did not give what you wanted. Several steps can be taken back one by one.', off: 'There is no step to take back.' };
const redo = { what: 'Does again the step Undo took back (Ctrl+Shift+Z).', when: 'You undid one step too many.', off: 'Nothing was undone.' };

export const HINTS = [
  // ── the top bar ──
  ['#choose, #startOpen', { name: 'Open', what: 'Opens an STL or OpenCTM mesh, or a model saved here (.untess).', when: 'To start on a part. Dropping the file on the page does the same.' }],
  ['#keep', { what: 'Saves the model as one .untess file: its mesh, its painting and its seams.', when: 'To go on with it in another browser or on another computer, or to keep a copy of your work. For a file to use in CAD, use STEP instead.', off: true }],
  ['#storage', { name: 'Storage', what: 'Lists the models you edited, which this browser keeps by itself.', when: 'To go on with an earlier model, or to delete those you no longer need.' }],
  ['#paintStep', { name: 'Paint', what: 'Opens or closes the panel with the tolerances, the pipeline and the button that paints.', when: 'To change how the mesh is painted, or to paint it again. A file opened is painted at once without it.' }],
  ['#paintClose', { name: 'Close Paint', what: 'Closes this panel. The settings are kept, and a painting that runs goes on.', when: 'To give the part more room.' }],
  ['#paint.running', { what: 'Stops the painting that is running.', when: 'It takes too long, or you want to change the tolerances first.' }],
  ['#paint.stale', { what: 'Paints the mesh again with the tolerances, the pipeline and the seams as they are now.', when: 'You changed one of them, or the seams: the painting shown was made with the earlier ones.' }],
  ['#paint', { what: 'Finds the surfaces of the mesh (planes, cylinders, cones and others) and colours the facets by them.', when: 'After opening a file, after drawing seams in Barriers, or after changing a tolerance. Check, Export and Surfaces need a painting.', off: 'Open a file first.' }],
  ['#step', { what: 'Builds a solid from the painting and downloads it as a STEP file.', when: 'The painting looks right and you want the part in a CAD program. To look for faults first, use Check.', off: true }],
  ['#labToggle', { name: 'Experimental features', what: 'Shows or hides the bar of experimental features.', when: 'To see how the mesh is read before painting, to paint one walk at a time, or to debug a painting. Everyday work does not need it.' }],
  ['#github', { name: 'GitHub', what: 'Opens the source code of Untessellator in a new tab.', when: 'To read the documentation or the code, or to report a problem.' }],
  ['#theme', { name: 'Theme', what: 'Switches between the dark and the light theme. The choice is remembered.', when: 'The page is too bright or too dark, or the colours of the part are hard to tell apart.' }],

  // ── the experimental bar ──
  ['#labGenerate', { name: 'Generate', what: 'Makes a mesh from numbers, such as a cylinder, a torus or a cup, and opens it as a file is.', when: 'To see how a known shape is read, with the steps, the noise or the uneven facets you choose.', off: 'The list of shapes is being read.' }],
  ['#shapesOpen', { name: 'Open', what: 'Opens the shape in the preview, in place of the file open now.', when: 'The numbers are as you want them.', off: 'These numbers make no shape: the line beside it says why.' }],
  ['#shapesCopy', { name: 'Copy parameters', what: 'Copies the shape and all its numbers to the clipboard, as a line of JSON.', when: 'To note how a mesh was made, or to put it in a report or a test.', off: 'These numbers make no shape: the line beside it says why.' }],
  ['#shapesReset', { what: 'Puts the numbers of this shape, and of the changes below it, back to their defaults.', when: 'You want to start again from the shape as it is given.' }],
  ['#shapesCancel', { what: 'Closes this without opening a shape. The numbers are remembered.', when: 'You want to keep the file open now.' }],
  ['#labPlanes', { what: 'Finds only the planes of the mesh, without painting it, each in its own colour.', when: 'To check whether the flat faces are recognised at the Point tolerance.', off: 'Open a file first, or wait until it is read.' }],
  ['#labLikeness', { what: 'Colours each edge by how alike the two facets beside it are.', when: 'To see why facets were, or were not, taken as one surface.', off: 'Open a file first, or wait until it is read.' }],
  ['#labLikeBorders', { what: 'Joins facets that are alike into groups, the first stage of the NG pipeline, and colours each group from red (low) to green (high).', when: 'To see where the NG pipeline is likely to begin.', off: 'Open a file first, or wait until it is read.' }],
  ['#labBorders', { what: 'Shows the lines where one face seems to meet another, read from the mesh alone. The painting is not changed.', when: 'To compare the borders the mesh itself shows with those of the painting.', off: 'Open a file first, or wait until it is read.' }],
  ['#labWaves', { what: 'Finds where one face meets another, smooth joins too, by following how the surface bends from every triangle. The painting is not changed.', when: 'To see where a face ends when the join is too smooth to show as an edge.', off: 'Open a file first, or wait until it is read.' }],
  ['#labRegions', { what: 'Splits the mesh into regions by merging groups of facets, without fitting surfaces. The painting is not changed.', when: 'To see how the mesh divides into faces before any painting.', off: 'Open a file first, or wait until it is read.' }],
  ['#labManual', { what: 'Lets you paint one walk at a time: click a facet, and the region is explored from it.', when: 'To study how a single region grows. To correct a painting by hand, use Edit instead.', off: 'Open a file first, or wait until it is read.' }],

  // ── the start card ──
  ['#sample', { name: 'Sample bracket', what: 'Opens a small bracket of planes, cylinders, cones and tori.', when: 'To try the page without a file of your own.' }],

  // ── the view bar ──
  ['#back', { name: 'Back', what: 'Leaves this view and returns to the painting.', when: 'You are done here, or need a button that works in the painting only.' }],
  ['[data-mode="mesh"]', { name: 'Colour by: plain', what: 'Shows the whole mesh in one grey.', when: 'To see the shape itself, without the colours of the painting.', off: 'This view has colours of its own.' }],
  ['[data-mode="group"]', { name: 'Colour by: group', what: 'Gives each group of facets, one surface each, its own colour.', when: 'To check where one surface ends and the next begins.', off: 'Paint the part first; some views have colours of their own.' }],
  ['[data-mode="type"]', { name: 'Colour by: type', what: 'Colours the facets by the kind of their surface: plane, cylinder, cone and so on.', when: 'To check that each face was read as the right kind.', off: 'Paint the part first; some views have colours of their own.' }],
  ['[data-mode="deviation"]', { name: 'Colour by: deviation', what: 'Colours the part by how far each corner of the mesh lies from its surface.', when: 'To find where the surfaces fit the mesh worst, or to choose the Point tolerance.', off: 'Paint the part first; some views have colours of their own.' }],
  ['[data-mode="face"]', { name: 'Colour by: face distance', what: 'Colours each facet by how far the midpoints of its edges lie from its surface.', when: 'The corners fit but a face still looks wrong, or to choose the Face tolerance.', off: 'Paint the part first; some views have colours of their own.' }],
  ['#edges', { when: 'To see the triangles of the mesh, or to hide them when they clutter the view. Light or dark lines: whichever shows better on the colours.' }],
  ['label:has(> #borders)', { name: 'Regions', what: 'Draws the border of each region as a thick line.', when: 'To see where each region ends under any colouring.', off: 'Paint the part first; the experiments\' views do not show it.' }],
  ['label:has(> #clouds)', { name: 'Points', what: 'Shows a few points spread over each region, in the region\'s colour.', when: 'To see the extent of each region at a glance.', off: 'There are no regions to show yet: paint the part first.' }],
  ['#surfaces', { what: 'Lets you click groups to see their whole fitted surfaces, and the curves in which they meet.', when: 'To check that two surfaces really meet, or how a surface goes on past its facets.', off: true }],
  ['#brep', { what: 'Shows the edges, corners and faces of the solid over the part, and where building it goes wrong.', when: 'Before downloading a STEP file, or when it is said not to be a valid solid.', off: true }],
  ['#edit', { what: 'Lets you paint by hand: fill, brush, erase, merge regions or change their kind. Leaving Edit applies the edits.', when: 'The painting has a wrong or missing region that other tolerances do not fix.', off: true }],
  ['#barriers', { what: 'Lets you draw seam lines on the mesh, which the NG pipeline does not cross.', when: 'Two faces that meet smoothly were painted as one. Draw the line between them, then paint again.', off: true }],
  ['#sideToggle', { name: 'Side panel', what: 'Shows or hides the panel on the left with the groups and the details.', when: 'To give the part more room, or to read the numbers of the painting.' }],

  // ── the navigation cube ──
  ['.nc-home', { name: 'Opening view', what: 'Shows the whole part again, from the front, the right and above.', when: 'You lost sight of the part, or want to start looking from a known side.' }],
  ['.nc-cell', { name: 'Navigation cube', what: (title) => `Turns the view to: ${title.toLowerCase()}.`, when: 'To look at the part straight from one side, edge or corner.' }],

  // ── Surfaces ──
  ['#meetClose', { name: 'Leave Surfaces', what: 'Closes Surfaces. The groups you chose are kept.', when: 'You are done looking at the surfaces.' }],
  ['#meetClear', { what: 'Unchooses every group.', when: 'To start again with other surfaces.' }],
  ['[data-drop]', { name: 'Leave out', what: 'Takes this group out of those chosen.', when: 'Its surface is in the way, or you no longer need it.' }],
  ['[data-pick]', { what: 'Lets you click points on the part, in order, near where the two surfaces meet. The curve is made along them instead of along the border.', when: 'The curve drawn is missing or runs the wrong way. One point is enough for a circle.' }],
  ['#meetPairs [data-undo]', { what: 'Takes back the last point you picked.', when: 'You clicked in the wrong place.' }],
  ['[data-unpick]', { what: 'Drops the points you picked: the curve is made from the border again.', when: 'The curve was better without your points.' }],

  // ── Check (the B-rep state) ──
  ['#brepPanel [data-close]', { name: 'Leave Check', what: 'Closes Check and returns to the painting.', when: 'You are done checking the solid.' }],
  ['[data-prev]', { name: 'Previous', what: 'Goes to the one before in this row and brings it into view.', when: 'To look through them one by one.' }],
  ['[data-go]', { name: 'Show', what: 'Brings this one into view.', when: 'You turned the part away and want to see it again.' }],
  ['[data-next]', { name: 'Next', what: 'Goes to the next one in this row and brings it into view.', when: 'To look through them one by one.' }],
  ['#brepPanel [data-fix]', { what: 'Opens Edit with the regions of this defect selected and in view.', when: 'To mend the painting there: merge the regions, change their type or paint them again. Then check again.' }],
  ['#brepPanel [data-surfaces]', { what: 'Opens Surfaces with these groups chosen.', when: 'To see why the surfaces do not meet where the solid needs them to.' }],

  // ── Edit: its tools ──
  ['#editPanel [data-close]', { name: 'Leave Edit', what: 'Applies the edits and shows the edited painting.', when: 'You are done editing. To drop the edits, use Discard edits first.' }],
  ['[data-tool="select"]', { what: 'Selects regions by click (Shift or Ctrl for several) and paints nothing. A drag turns the view.', when: 'To merge regions, change their kind or remove them: select them, then right-click.' }],
  ['[data-tool="bucket"]', { what: 'Click an unpainted facet: the region round it is found by itself.', when: 'A whole face is unpainted. Try this first; use the Brush where it takes too much or too little.' }],
  ['[data-tool="brush"]', { what: 'Drag over the part to paint facets by hand.', when: 'The Bucket does not find the face, or a border needs a small correction.' }],
  ['[data-tool="eraser"]', { what: 'Drag over the part to unpaint facets.', when: 'A region took facets of its neighbour. For a whole region, use the Region eraser.' }],
  ['[data-tool="wipe"]', { what: 'Click a region to remove it whole, or drag across several.', when: 'A region is wrong altogether and you want to paint it again.' }],
  ['[data-tool="patch"][data-makes="extrusion"]', { what: 'Click a space to fit an extrusion to it: a profile swept straight along one direction, which is found. The space under the pointer is lit.', when: 'The face is a curved profile pulled straight. If the space lit is too large, draw a seam in Barriers first.' }],
  ['[data-makemenu]', { name: 'Add patch or extrusion', what: 'Chooses what the tool beside it adds: a patch or an extrusion.', when: 'The face is a profile swept straight (take Extrusion), or bends more than one way (take Patch).' }],
  ['[data-make="extrusion"]', { what: 'The tool adds extrusions: a profile swept straight along one direction, which is found.', when: 'The face is a curved profile pulled straight. It has fewer control points than a patch and a cleaner STEP face.' }],
  ['[data-make]', { what: 'The tool adds patches: free-form B-spline surfaces.', when: 'The face bends more than one way, so that no straight sweep makes it.' }],
  ['[data-tool="patch"]', { what: 'Click a space to fit a free-form surface (a B-spline patch) to it. The space under the pointer is lit.', when: 'The face is no plane, cylinder or other simple shape. If the space lit is too large, draw a seam in Barriers first.' }],
  ['[data-fill="extrusions"]', { what: 'Finds the faces swept straight from a free profile among the unpainted facets, and paints each as one extrusion. Everything else stays as it is.', when: 'The part has gear flanks, cams or mouldings, and the mesh comes straight from a CAD program. Use it before Paint the rest.', off: true }],
  ['[data-fill="patches"]', { what: 'Finds the faces that bend both ways among the unpainted facets, and paints each as one patch. Everything else stays as it is.', when: 'The part has smooth free-form faces. Use it before Paint the rest, which would cut them into many small pieces.', off: true }],
  ['[data-fill="rest"]', { what: 'Paints every facet still unpainted. The regions there stay as they are.', when: 'You painted the difficult faces by hand and want the rest done for you.', off: true }],
  ['[data-demoted]', { what: 'Unpaints the faces that the solid could not keep on their surfaces and left as facets. The solid is built first if it is not yet.', when: 'Check lists faces demoted to facets: remove them here, then paint them again with Bucket or Brush.', off: true }],
  ['#editPanel [data-clear]', { what: 'Unpaints the whole part. Undo brings it back.', when: 'To paint the part by hand from nothing.', off: 'Nothing is painted.' }],
  ['[data-discard]', { what: 'Returns to the painting as it was when you entered Edit. Undo brings the edits back.', when: 'The edits made it worse and you want to start over.', off: 'Nothing was changed yet.' }],

  // ── Edit: a patch's curves ──
  ['[data-unc]', { name: 'Remove curve', what: 'Removes this curve, and the patch is fitted without it.', when: 'The curve bends the patch the wrong way.' }],
  ['[data-padd="u"]', { what: 'Click an edge in the patch: a curve is tracked from it to the patch\'s border, and the surface is laid along it in its U direction. Right-click, then Apply, when it is done.', when: 'The patch does not follow the shape. Draw the curve along a line you see on the part.' }],
  // (an extrusion's, before a patch's V curve)
  ['[data-padd="v"][data-sweep]', { what: 'Click an edge that runs along the sweep: the extrusion then goes exactly in that direction. Right-click, then Apply, when the line is done.', when: 'The direction found is a little off, as on a short or shallow face, or you want to mark where a flat runs into an arc.' }],
  ['[data-padd="v"]', { what: 'Click an edge in the patch: a curve is tracked from it to the patch\'s border, and the surface is laid along it in its V direction. Right-click, then Apply, when it is done.', when: 'The patch needs guiding across the U curves too.' }],
  ['[data-pdone]', { name: 'Done', what: 'Leaves the patch or extrusion and returns to Edit (Escape too).', when: 'The surface follows the part as you want it.' }],
  ['[data-pstep="0"]', { name: 'Coarser', what: 'Fits the surface again with fewer control points.', when: 'The surface ripples, or a simpler one is close enough.', off: 'The surface is being fitted.' }],
  ['[data-pstep="1"]', { name: 'Finer', what: 'Fits the surface again with more control points.', when: 'The surface lies too far from the mesh.', off: 'The surface is being fitted.' }],
  ['[data-pptolback]', { name: 'Reset resolution', what: 'Fits the surface again at the painting\'s own tolerance.', when: 'Coarser or Finer did not help.', off: 'The surface is at the painting\'s tolerance already, or is being fitted.' }],

  // ── Edit: a region's menu ──
  ['[data-merge]', { what: 'Joins the selected regions into one, on a surface fitted to them all.', when: 'One face was painted as several regions.' }],
  // (a linear extrusion, 7 of edit.js's KINDS, before the other kinds' one hint)
  ['[data-retypeall="7"]', { what: 'Fits each selected region again as a profile swept straight along one direction, which is found for you. One that cannot be fitted stays as it is.', when: 'Several regions are straight along one direction, but no planes, cylinders or cones.' }],
  ['[data-retypeall]', { what: 'Fits each selected region again as this kind of surface. One that cannot be fitted stays as it is.', when: 'Several regions were read as the wrong kind.' }],
  ['[data-removeall]', { what: 'Removes the selected regions; their facets become unpainted (Delete too).', when: 'They are wrong and you want to paint that place again.' }],
  ['[data-retype="7"]', { what: 'Fits this region again as a profile swept straight along one direction, which is found for you.', when: 'The face is curved one way and straight the other, but no cylinder or cone: a moulding or a cam, for example. It is simpler than a patch.' }],
  ['[data-retype]', { what: 'Fits this region again as this kind of surface.', when: 'The region has the right facets but was read as the wrong kind.' }],
  // (a linear extrusion's, before a patch's)
  ['[data-patchedit="extrusion"]', { what: 'Opens the extrusion to set its direction with a line you draw, make its profile simpler or finer, and see its surface.', when: 'The extrusion ripples, lies too far from the mesh, or has more control points than it needs.' }],
  ['[data-patchedit]', { what: 'Opens the patch to guide its surface with curves you draw.', when: 'The patch does not follow the shape of the part well enough.' }],
  ['#editMenu [data-remove]', { what: 'Removes this region; its facets become unpainted.', when: 'The region is wrong and you want to paint that place again.' }],

  // ── Barriers ──
  ['#barriersPanel [data-close]', { name: 'Leave Barriers', what: 'Closes Barriers. The seams are kept while the file is open.', when: 'The seams are drawn: Paint again, or use the Bucket in Edit, for them to take effect.' }],
  ['[data-arm]', { what: 'Click an edge where two faces meet: the seam is tracked both ways from it. More clicks hold it on the edges it must follow. Right-click, then Apply, when it is done.', when: 'Two faces meet so smoothly that they are painted as one.', off: 'The edges of the mesh are still being read.' }],
  ['[data-done]', { what: 'Ends the work on this seam and keeps it (Escape too).', when: 'The seam runs where you want it.', off: 'No seam is active.' }],
  ['[data-suggest]', { what: 'Looks for borders where surfaces meet smoothly and offers them as seams. It misses some, and some it offers are no borders.', when: 'Before drawing seams by hand, to have most of them at once.', off: 'The edges of the mesh are still being read.' }],
  ['[data-take]', { what: 'Makes this suggestion a seam of yours. Undo takes it back.', when: 'It runs along a border the part has.' }],
  ['[data-nohint]', { what: 'Drops this suggestion.', when: 'It runs where the part has no border.' }],
  ['[data-takesure]', { what: 'Makes every sure suggestion (green) a seam, one step for Undo.', when: 'You have looked them over and dropped the wrong ones.', off: 'None of the suggestions is sure.' }],
  ['[data-nohints]', { what: 'Drops every suggestion. Your seams stay.', when: 'You want none of those left.' }],
  ['#barriersPanel [data-remove]', { name: 'Remove seam', what: 'Removes this seam line.', when: 'It runs in the wrong place, or is no longer needed.' }],
  ['#barriersPanel [data-clear]', { what: 'Removes every seam line. Undo brings them back.', when: 'To draw the seams anew.', off: 'There are no seams.' }],

  // ── Edit, its patches and Barriers ──
  ['[data-undo]', undo],
  ['[data-redo]', redo],

  // ── the right click's menu of a line (lines.js, menuPlan): its titles name the line meant, so they say what ──
  ['[data-m="apply"]', { when: 'The line runs where you want it.' }],
  ['[data-m="cancel"]', { when: 'You do not want this line.' }],
  ['[data-m="flag"], [data-m="stop"]', { when: 'The line runs on too far: end it at this edge.' }],
  ['[data-m="unbase"]', { what: 'Lets go of this edge: the line need not run along it any more.', when: 'The line was held on a wrong edge.' }],
  ['[data-m="base"]', { when: 'The line strays from where the faces meet: hold it on an edge you are sure of.' }],
  ['[data-m="choose"]', { when: 'To change a line you drew before.' }],
  ['[data-m="unline"]', { what: 'Removes the whole line.', when: 'The line is in the wrong place, or no longer needed.' }],
  ['[data-m="fit"]', { when: 'The mesh has no line of edges where the faces meet, so tracking zigzags or stops.' }],
  ['[data-m="track"]', { when: 'The mesh has edges running along the line you want.' }],
  ['[data-m="point"]', { when: 'The curve strays from where the faces meet: hold it at a vertex you are sure of.' }],
  ['[data-m="unpoint"]', { when: 'The curve was led through a wrong vertex.' }],
  ['[data-m="loop"]', { when: 'The border goes all the way round, as about a boss, or no longer should.' }],
  ['[data-m^="new:"], [data-m^="arm:"]', { when: 'To draw another line.' }],
  ['[data-m="mx:jump"]', { when: 'The surface looks too soft or too sharp across this curve.' }],
  ['[data-m]', {}],

  // ── the bodies ──
  ['#bodyPaint', { what: 'Paints only the chosen body again, at the tolerance beside it. The other bodies stay as they are.', when: 'One body of the part needs another tolerance than the rest.', off: true }],

  // ── the models kept, and the question before a STEP file ──
  ['[data-restore]', { what: 'Opens this model with its painting and its seams, as you left it.', when: 'To go on with it.', off: 'It is open already, or this version of the page cannot read it.' }],
  ['[data-delete]', { what: 'Deletes this model from the browser. It cannot be brought back.', when: 'You no longer need it. To keep a copy, restore it and Save it as a file first.' }],
  ['#storageClose', { what: 'Closes this list. The models stay kept.', when: 'To go on without opening any of them. The Storage button opens the list again.' }],
  ['#stepAskAgain', { what: 'Builds the solid again, giving up at most this share of its area to plain facets.', when: 'The solid is not valid: a larger share may let the check repair it. A smaller share keeps more true surfaces.' }],
  ['#stepAskCancel', { what: 'Closes this question without downloading.', when: 'To correct the painting first. Check shows where the faults are.' }],
  ['#stepAskSave', { what: 'Downloads the STEP file as it is, with what is said above.', when: 'You accept that, or your CAD program can repair the rest.' }],

  // ── manual painting ──
  ['.manual-save', { what: 'Downloads the record of how this region was found, as text.', when: 'To study it or to attach it to a report.' }],
  ['.manual-timeline', { what: 'Plays the walk that found this region, decision by decision, on the mesh.', when: 'To see why the region took these facets.' }],
  ['#manualReset', { what: 'Removes every region painted here.', when: 'To start the manual painting anew.' }],

  // ── the debugger ──
  ['#dbgBackTo', { what: 'Leaves this recording and goes back to where you opened it.', when: 'You are done with this walk.' }],
  ['#dbgFirst', { name: 'To the start', what: 'Goes back to the first decision recorded.', when: 'To watch the painting from the beginning.' }],
  ['#dbgBack', { name: 'One back', what: 'Goes back by one decision.', when: 'To look again at what just happened.' }],
  ['#dbgPlay', { name: 'Play or pause', what: 'Plays the decisions one after another, at the speed chosen beside it, or stops there.', when: 'To watch the regions grow.' }],
  ['#dbgStep', { name: 'One on', what: 'Goes on by one decision.', when: 'To follow a difficult place closely.' }],
  ['#dbgNext', { name: 'Next of this kind', what: 'Runs on to the next decision of the kind chosen, and of the facet or region if one is given.', when: 'To find one event without stepping through all of them.' }],
  ['#dbgZoomOut', { name: 'Zoom out', what: 'Shows a longer part of the timeline (−).', when: 'To find your way in the recording.' }],
  ['#dbgZoomIn', { name: 'Zoom in', what: 'Shows a shorter part of the timeline, round the selected decision (+).', when: 'The decisions lie too close together to tell apart.' }],
  ['#dbgZoomAll', { name: 'Whole timeline', what: 'Shows the whole recording (0).', when: 'You zoomed in and lost your place.' }],
  ['#dbgCopy', { name: 'Copy', what: 'Copies every decision, in full words, to the clipboard.', when: 'To search them in a text editor or to attach them to a report.' }],
  ['#dbgSp', { what: 'Opens a window with the surfaces the NG walk is weighing at the selected decision.', when: 'To see why one kind of surface won over another.' }],
  ['#spClose', { name: 'Close', what: 'Closes this window.', when: 'You are done with it. The NG walk button opens it again.' }],
];

// what holds a hint: the buttons, and the two that look like one
const HELD = 'button, #github, .modebar label';

// The button's hint as the card says it (null: it has none). `title` is the title it has when it is not held back.
export function hintOf(el, title) {
  const hint = HINTS.find(([selector]) => el.matches(selector))?.[1];
  if (!hint) return null;
  const what = typeof hint.what === 'function' ? hint.what(title) : hint.what ?? title;
  const disabled = (el.control ?? el).disabled === true;
  const off = !disabled || !hint.off ? '' : hint.off === true ? title.replace(/^[^:]*: /, '').replace(/^once /, 'it will be, once ') : hint.off;
  return { name: hint.name ?? el.textContent.trim(), what, when: hint.when ?? '', off: off && off[0].toUpperCase() + off.slice(1) };
}

// The hints switched on for the whole page: buttons made later have theirs too.
export function hints() {
  const card = document.createElement('div');
  card.id = 'hintCard';
  card.className = 'hint-card small';
  card.setAttribute('role', 'tooltip');
  // a popover lies over an open dialog too
  card.popover = 'manual';
  card.hidden = true;
  document.body.append(card);

  let on = null, title = null, timer = 0, held = false;
  const line = (cls, label, text) => {
    const p = document.createElement('p');
    p.className = cls;
    if (label) { const b = document.createElement('b'); b.textContent = `${label} `; p.append(b); }
    p.append(text);
    return p;
  };
  function hide() {
    clearTimeout(timer);
    if (card.hidden) return;
    card.hidePopover?.();
    card.hidden = true;
  }
  function show() {
    const at = on?.isConnected ? on.getBoundingClientRect() : null, hint = at?.width ? hintOf(on, title ?? '') : null;
    if (!hint) { hide(); return; }
    const head = document.createElement('b');
    head.textContent = hint.name;
    card.replaceChildren(head);
    if (hint.what) card.append(line('hint-what', '', hint.what));
    if (hint.when) card.append(line('hint-when', 'When to use:', hint.when));
    if (hint.off) card.append(line('hint-off', 'Not available now:', hint.off));
    if (card.hidden) { card.hidden = false; card.showPopover?.(); }
    // under the button, over it where there is no room, and always inside the page
    const w = card.offsetWidth, h = card.offsetHeight, gap = 8;
    const below = at.bottom + gap + h <= innerHeight - gap;
    card.style.left = `${Math.max(gap, Math.min(at.left, innerWidth - w - gap))}px`;
    card.style.top = `${Math.max(gap, below ? at.bottom + gap : at.top - gap - h)}px`;
  }
  // a title given while it is held back (the page tells a button's state there): held back too, the card up to date
  const watch = new MutationObserver(() => {
    if (!on) return;
    if (on.getAttribute('title')) { title = on.title; on.title = ''; }
    if (!card.hidden) show();
  });
  function leave() {
    hide();
    watch.disconnect();
    if (on && !on.getAttribute('title')) { if (title === null) on.removeAttribute('title'); else on.title = title; }
    on = null;
  }
  function enter(el) {
    on = el;
    held = false;
    title = el.getAttribute('title');
    // empty, not removed: without one the browser shows the title of what the button lies in
    el.title = '';
    watch.observe(el, { attributes: true, attributeFilter: ['title', 'disabled', 'class'] });
    timer = setTimeout(() => { show(); held = !card.hidden; }, HOLD_MS);
  }
  const listen = (type, f) => addEventListener(type, f, { capture: true, passive: type !== 'click' });
  listen('pointerover', (e) => {
    const el = e.target.closest?.(HELD) ?? null;
    if (el === on) return;
    leave();
    if (el && HINTS.some(([selector]) => el.matches(selector))) enter(el);
  });
  // out of the window, or a finger lifted
  listen('pointerout', (e) => { if (!e.relatedTarget) leave(); });
  // pressed with a mouse: it is known what it does. A finger is held on it to read
  listen('pointerdown', (e) => { if (e.pointerType !== 'touch') hide(); else held = false; });
  // a finger held until the hint showed asked for the hint: lifting it does not press the button
  listen('click', (e) => {
    if (held && e.pointerType === 'touch') { e.preventDefault(); e.stopImmediatePropagation(); }
    held = false;
  });
  for (const type of ['keydown', 'wheel', 'scroll', 'resize', 'blur']) listen(type, (e) => { if (type !== 'blur' || e.target === window) hide(); });
}
