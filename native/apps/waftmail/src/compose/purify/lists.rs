//! DOMPurify 3.5.0's lists as `cleanMailBody` configures them (`src/lib/emailSanitizer.ts`).
//! Generated from `node_modules/dompurify/dist/purify.es.mjs`; the equivalence test
//! (`tests/sanitize_equivalence.rs`) checks them against that file and the engine.
//! Every list is sorted (byte order) for binary search.

pub(crate) fn contains(list: &[&str], value: &str) -> bool {
    list.binary_search(&value).is_ok()
}

/// WaftMail's `FORBID_TAGS`.
pub(crate) const FORBID_TAGS: &[&str] =
    &["base", "button", "embed", "form", "iframe", "input", "link", "meta", "object", "script"];

/// WaftMail's `FORBID_ATTR`.
pub(crate) const FORBID_ATTR: &[&str] = &["onclick", "onerror", "onfocus", "onload", "onmouseover"];

/// `DEFAULT_FORBID_CONTENTS`: disallowed elements whose content is dropped with them.
pub(crate) const FORBID_CONTENTS: &[&str] = &[
    "annotation-xml", "audio", "colgroup", "desc", "foreignobject", "head", "iframe", "math", "mi", "mn", "mo",
    "ms", "mtext", "noembed", "noframes", "noscript", "plaintext", "script", "selectedcontent", "style", "svg",
    "template", "thead", "title", "video", "xmp",
];

/// `DEFAULT_URI_SAFE_ATTRIBUTES`: allowed attributes whose value is not checked as a URI.
pub(crate) const URI_SAFE_ATTRIBUTES: &[&str] = &[
    "alt", "class", "for", "id", "label", "name", "pattern", "placeholder", "role", "style", "summary", "title",
    "value", "xmlns",
];

/// `DEFAULT_DATA_URI_TAGS`: elements whose `src`/`href`/`xlink:href` may be a `data:` URI.
pub(crate) const DATA_URI_TAGS: &[&str] = &["audio", "image", "img", "source", "track", "video"];

/// `VOID_ELEMENTS`.
pub(crate) const VOID_ELEMENTS: &[&str] = &[
    "area", "base", "basefont", "bgsound", "br", "col", "embed", "frame", "hr", "img", "input", "keygen", "link",
    "meta", "param", "source", "track", "wbr",
];

/// `LITERAL_TEXT_ELEMENTS`.
pub(crate) const LITERAL_TEXT_ELEMENTS: &[&str] =
    &["iframe", "noembed", "noframes", "noscript", "plaintext", "script", "style", "xmp"];

/// `ESCAPABLE_TEXT_ELEMENTS`.
pub(crate) const ESCAPABLE_TEXT_ELEMENTS: &[&str] = &["textarea", "title"];

/// `COMMON_SVG_AND_HTML_ELEMENTS`.
pub(crate) const COMMON_SVG_AND_HTML_ELEMENTS: &[&str] = &["a", "font", "script", "style", "title"];

/// `DEFAULT_MATHML_TEXT_INTEGRATION_POINTS`.
pub(crate) const MATHML_TEXT_INTEGRATION_POINTS: &[&str] = &["mi", "mn", "mo", "ms", "mtext"];

/// `DEFAULT_HTML_INTEGRATION_POINTS`.
pub(crate) const HTML_INTEGRATION_POINTS: &[&str] = &["annotation-xml"];

/// `RESERVED_CUSTOM_ELEMENT_NAMES` (unused: no `CUSTOM_ELEMENT_HANDLING` is configured).
#[allow(dead_code)]
pub(crate) const RESERVED_CUSTOM_ELEMENT_NAMES: &[&str] = &[
    "annotation-xml", "color-profile", "font-face", "font-face-format", "font-face-name", "font-face-src",
    "font-face-uri", "missing-glyph",
];

/// Names a `<form>`'s named elements must not take: the properties `_isClobbered` probes.
pub(crate) const FORM_CLOBBER_PROBES: &[&str] = &[
    "attributes", "childNodes", "getAttributeNode", "hasChildNodes", "insertBefore", "namespaceURI", "nodeName",
    "nodeType", "removeAttribute", "removeAttributeNode", "removeChild", "setAttribute", "textContent",
];

/// DOMPurify's default `ALLOWED_TAGS` (html, svg, svgFilters, mathMl and `#text`, lower-cased), plus `tbody` which it adds when `table` is allowed.
pub(crate) const ALLOWED_TAGS: &[&str] = &[
    "#text", "a", "abbr", "acronym", "address", "altglyph", "altglyphdef", "altglyphitem",
    "animatecolor", "animatemotion", "animatetransform", "area", "article", "aside", "audio", "b",
    "bdi", "bdo", "big", "blink", "blockquote", "body", "br", "button", "canvas", "caption",
    "center", "circle", "cite", "clippath", "code", "col", "colgroup", "content", "data",
    "datalist", "dd", "decorator", "defs", "del", "desc", "details", "dfn", "dialog", "dir", "div",
    "dl", "dt", "element", "ellipse", "em", "feblend", "fecolormatrix", "fecomponenttransfer",
    "fecomposite", "feconvolvematrix", "fediffuselighting", "fedisplacementmap", "fedistantlight",
    "fedropshadow", "feflood", "fefunca", "fefuncb", "fefuncg", "fefuncr", "fegaussianblur",
    "feimage", "femerge", "femergenode", "femorphology", "feoffset", "fepointlight",
    "fespecularlighting", "fespotlight", "fetile", "feturbulence", "fieldset", "figcaption",
    "figure", "filter", "font", "footer", "form", "g", "glyph", "glyphref", "h1", "h2", "h3", "h4",
    "h5", "h6", "head", "header", "hgroup", "hkern", "hr", "html", "i", "image", "img", "input",
    "ins", "kbd", "label", "legend", "li", "line", "lineargradient", "main", "map", "mark",
    "marker", "marquee", "mask", "math", "menclose", "menu", "menuitem", "merror", "metadata",
    "meter", "mfenced", "mfrac", "mglyph", "mi", "mlabeledtr", "mmultiscripts", "mn", "mo", "mover",
    "mpadded", "mpath", "mphantom", "mprescripts", "mroot", "mrow", "ms", "mspace", "msqrt",
    "mstyle", "msub", "msubsup", "msup", "mtable", "mtd", "mtext", "mtr", "munder", "munderover",
    "nav", "nobr", "ol", "optgroup", "option", "output", "p", "path", "pattern", "picture",
    "polygon", "polyline", "pre", "progress", "q", "radialgradient", "rect", "rp", "rt", "ruby",
    "s", "samp", "search", "section", "select", "shadow", "slot", "small", "source", "spacer",
    "span", "stop", "strike", "strong", "style", "sub", "summary", "sup", "svg", "switch", "symbol",
    "table", "tbody", "td", "template", "text", "textarea", "textpath", "tfoot", "th", "thead",
    "time", "title", "tr", "track", "tref", "tspan", "tt", "u", "ul", "var", "video", "view",
    "vkern", "wbr",
];

/// DOMPurify's default `ALLOWED_ATTR` (html, svg, mathMl, xml), plus WaftMail's `ADD_ATTR` (`target`, `data-waftmail-src`).
pub(crate) const ALLOWED_ATTR: &[&str] = &[
    "accent", "accent-height", "accentunder", "accept", "accumulate", "action", "additive", "align",
    "alignment-baseline", "alt", "amplitude", "ascent", "attributename", "attributetype",
    "autocapitalize", "autocomplete", "autopictureinpicture", "autoplay", "azimuth", "background",
    "basefrequency", "baseline-shift", "begin", "bevelled", "bgcolor", "bias", "border", "by",
    "capture", "cellpadding", "cellspacing", "checked", "cite", "class", "clear", "clip",
    "clip-path", "clip-rule", "clippathunits", "close", "color", "color-interpolation",
    "color-interpolation-filters", "color-profile", "color-rendering", "cols", "colspan",
    "columnalign", "columnlines", "columnspacing", "columnspan", "command", "commandfor",
    "controls", "controlslist", "coords", "crossorigin", "cx", "cy", "d", "data-waftmail-src",
    "datetime", "decoding", "default", "denomalign", "depth", "diffuseconstant", "dir", "direction",
    "disabled", "disablepictureinpicture", "disableremoteplayback", "display", "displaystyle",
    "divisor", "dominant-baseline", "download", "draggable", "dur", "dx", "dy", "edgemode",
    "elevation", "encoding", "enctype", "end", "enterkeyhint", "exponent", "exportparts", "face",
    "fence", "fill", "fill-opacity", "fill-rule", "filter", "filterunits", "flood-color",
    "flood-opacity", "font-family", "font-size", "font-size-adjust", "font-stretch", "font-style",
    "font-variant", "font-weight", "for", "frame", "fx", "fy", "g1", "g2", "glyph-name", "glyphref",
    "gradienttransform", "gradientunits", "headers", "height", "hidden", "high", "href", "hreflang",
    "id", "image-rendering", "in", "in2", "inert", "inputmode", "integrity", "intercept", "ismap",
    "k", "k1", "k2", "k3", "k4", "kernelmatrix", "kernelunitlength", "kerning", "keypoints",
    "keysplines", "keytimes", "kind", "label", "lang", "largeop", "length", "lengthadjust",
    "letter-spacing", "lighting-color", "linethickness", "list", "loading", "local", "loop", "low",
    "lquote", "lspace", "marker-end", "marker-mid", "marker-start", "markerheight", "markerunits",
    "markerwidth", "mask", "mask-type", "maskcontentunits", "maskunits", "mathbackground",
    "mathcolor", "mathsize", "mathvariant", "max", "maxlength", "maxsize", "media", "method", "min",
    "minlength", "minsize", "mode", "movablelimits", "multiple", "muted", "name", "nonce",
    "noshade", "notation", "novalidate", "nowrap", "numalign", "numoctaves", "offset", "opacity",
    "open", "operator", "optimum", "order", "orient", "orientation", "origin", "overflow",
    "paint-order", "part", "path", "pathlength", "pattern", "patterncontentunits",
    "patterntransform", "patternunits", "placeholder", "playsinline", "pointer-events", "points",
    "popover", "popovertarget", "popovertargetaction", "poster", "preload", "preservealpha",
    "preserveaspectratio", "primitiveunits", "pubdate", "r", "radiogroup", "radius", "readonly",
    "refx", "refy", "rel", "repeatcount", "repeatdur", "required", "restart", "result", "rev",
    "reversed", "role", "rotate", "rowalign", "rowlines", "rows", "rowspacing", "rowspan", "rquote",
    "rspace", "rx", "ry", "scale", "scope", "scriptlevel", "scriptminsize", "scriptsizemultiplier",
    "seed", "selected", "selection", "separator", "separators", "shape", "shape-rendering", "size",
    "sizes", "slope", "slot", "span", "specularconstant", "specularexponent", "spellcheck",
    "spreadmethod", "src", "srclang", "srcset", "start", "startoffset", "stddeviation", "step",
    "stitchtiles", "stop-color", "stop-opacity", "stretchy", "stroke", "stroke-dasharray",
    "stroke-dashoffset", "stroke-linecap", "stroke-linejoin", "stroke-miterlimit", "stroke-opacity",
    "stroke-width", "style", "subscriptshift", "summary", "supscriptshift", "surfacescale",
    "symmetric", "systemlanguage", "tabindex", "tablevalues", "target", "targetx", "targety",
    "text-anchor", "text-decoration", "text-orientation", "text-rendering", "textlength", "title",
    "transform", "transform-origin", "translate", "type", "u1", "u2", "unicode", "usemap", "valign",
    "value", "values", "vector-effect", "version", "vert-adv-y", "vert-origin-x", "vert-origin-y",
    "viewbox", "visibility", "voffset", "width", "word-spacing", "wrap", "writing-mode", "x", "x1",
    "x2", "xchannelselector", "xlink:href", "xlink:title", "xml:id", "xml:space", "xmlns",
    "xmlns:xlink", "y", "y1", "y2", "ychannelselector", "z", "zoomandpan",
];

/// `ALL_SVG_TAGS`: svg, svgFilters and svgDisallowed.
pub(crate) const ALL_SVG_TAGS: &[&str] = &[
    "a", "altglyph", "altglyphdef", "altglyphitem", "animate", "animatecolor", "animatemotion",
    "animatetransform", "circle", "clippath", "color-profile", "cursor", "defs", "desc", "discard",
    "ellipse", "feblend", "fecolormatrix", "fecomponenttransfer", "fecomposite", "feconvolvematrix",
    "fediffuselighting", "fedisplacementmap", "fedistantlight", "fedropshadow", "feflood",
    "fefunca", "fefuncb", "fefuncg", "fefuncr", "fegaussianblur", "feimage", "femerge",
    "femergenode", "femorphology", "feoffset", "fepointlight", "fespecularlighting", "fespotlight",
    "fetile", "feturbulence", "filter", "font", "font-face", "font-face-format", "font-face-name",
    "font-face-src", "font-face-uri", "foreignobject", "g", "glyph", "glyphref", "hatch",
    "hatchpath", "hkern", "image", "line", "lineargradient", "marker", "mask", "mesh",
    "meshgradient", "meshpatch", "meshrow", "metadata", "missing-glyph", "mpath", "path", "pattern",
    "polygon", "polyline", "radialgradient", "rect", "script", "set", "solidcolor", "stop", "style",
    "svg", "switch", "symbol", "text", "textpath", "title", "tref", "tspan", "unknown", "use",
    "view", "vkern",
];

/// `ALL_MATHML_TAGS`: mathMl and mathMlDisallowed.
pub(crate) const ALL_MATHML_TAGS: &[&str] = &[
    "annotation", "annotation-xml", "maction", "maligngroup", "malignmark", "math", "menclose",
    "merror", "mfenced", "mfrac", "mglyph", "mi", "mlabeledtr", "mlongdiv", "mmultiscripts", "mn",
    "mo", "mover", "mpadded", "mphantom", "mprescripts", "mroot", "mrow", "ms", "mscarries",
    "mscarry", "msgroup", "msline", "mspace", "msqrt", "msrow", "mstack", "mstyle", "msub",
    "msubsup", "msup", "mtable", "mtd", "mtext", "mtr", "munder", "munderover", "none", "semantics",
];

/// Property names of the inert document and of a `<form>` in WebKit (`value in document || value in formElement`), as `native/scripts/export-sanitized.mjs` reads them (`clobber-names.json`).
pub(crate) const CLOBBER_NAMES: &[&str] = &[
    "ATTRIBUTE_NODE", "CDATA_SECTION_NODE", "COMMENT_NODE", "DOCUMENT_FRAGMENT_NODE",
    "DOCUMENT_NODE", "DOCUMENT_POSITION_CONTAINED_BY", "DOCUMENT_POSITION_CONTAINS",
    "DOCUMENT_POSITION_DISCONNECTED", "DOCUMENT_POSITION_FOLLOWING",
    "DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC", "DOCUMENT_POSITION_PRECEDING",
    "DOCUMENT_TYPE_NODE", "ELEMENT_NODE", "ENTITY_NODE", "ENTITY_REFERENCE_NODE", "NOTATION_NODE",
    "PROCESSING_INSTRUCTION_NODE", "TEXT_NODE", "URL", "__defineGetter__", "__defineSetter__",
    "__lookupGetter__", "__lookupSetter__", "__proto__", "acceptCharset", "accessKey",
    "accessKeyLabel", "action", "activeElement", "activeViewTransition", "addEventListener",
    "adoptNode", "adoptedStyleSheets", "after", "alinkColor", "all", "anchors", "animate", "append",
    "appendChild", "applets", "ariaActiveDescendantElement", "ariaAtomic", "ariaAutoComplete",
    "ariaBrailleLabel", "ariaBrailleRoleDescription", "ariaBusy", "ariaChecked", "ariaColCount",
    "ariaColIndex", "ariaColIndexText", "ariaColSpan", "ariaControlsElements", "ariaCurrent",
    "ariaDescribedByElements", "ariaDescription", "ariaDetailsElements", "ariaDisabled",
    "ariaErrorMessageElements", "ariaExpanded", "ariaFlowToElements", "ariaHasPopup", "ariaHidden",
    "ariaInvalid", "ariaKeyShortcuts", "ariaLabel", "ariaLabelledByElements", "ariaLevel",
    "ariaLive", "ariaModal", "ariaMultiLine", "ariaMultiSelectable", "ariaOrientation",
    "ariaOwnsElements", "ariaPlaceholder", "ariaPosInSet", "ariaPressed", "ariaReadOnly",
    "ariaRelevant", "ariaRequired", "ariaRoleDescription", "ariaRowCount", "ariaRowIndex",
    "ariaRowIndexText", "ariaRowSpan", "ariaSelected", "ariaSetSize", "ariaSort", "ariaValueMax",
    "ariaValueMin", "ariaValueNow", "ariaValueText", "assignedSlot", "attachInternals",
    "attachShadow", "attributeStyleMap", "attributes", "autocomplete", "autocorrect", "autofocus",
    "baseURI", "before", "bgColor", "blur", "body", "captureEvents", "caretPositionFromPoint",
    "caretRangeFromPoint", "characterSet", "charset", "checkValidity", "checkVisibility",
    "childElementCount", "childNodes", "children", "classList", "className", "clear", "click",
    "clientHeight", "clientLeft", "clientTop", "clientWidth", "cloneNode", "close", "closest",
    "compareDocumentPosition", "compatMode", "computedStyleMap", "constructor", "contains",
    "contentEditable", "contentType", "cookie", "createAttribute", "createAttributeNS",
    "createCDATASection", "createComment", "createDocumentFragment", "createElement",
    "createElementNS", "createEvent", "createExpression", "createNSResolver", "createNodeIterator",
    "createProcessingInstruction", "createRange", "createTextNode", "createTouch",
    "createTouchList", "createTreeWalker", "cue", "cuebackground", "currentCSSZoom",
    "currentScript", "customElementRegistry", "dataset", "defaultView", "designMode", "dir",
    "dispatchEvent", "doctype", "documentElement", "documentURI", "domain", "draggable",
    "elementFromPoint", "elements", "elementsFromPoint", "embeds", "encoding", "enctype",
    "enterKeyHint", "evaluate", "execCommand", "exitFullscreen", "exitPictureInPicture",
    "exitPointerLock", "fgColor", "firstChild", "firstElementChild", "focus", "fonts", "forms",
    "fragmentDirective", "fullscreen", "fullscreenElement", "fullscreenEnabled", "getAnimations",
    "getAttribute", "getAttributeNS", "getAttributeNames", "getAttributeNode", "getAttributeNodeNS",
    "getBoundingClientRect", "getCSSCanvasContext", "getClientRects", "getElementById",
    "getElementsByClassName", "getElementsByName", "getElementsByTagName", "getElementsByTagNameNS",
    "getHTML", "getRootNode", "getSelection", "hasAttribute", "hasAttributeNS", "hasAttributes",
    "hasChildNodes", "hasFocus", "hasOwnProperty", "hasPointerCapture", "hasStorageAccess", "head",
    "headingOffset", "headingReset", "hidden", "hidePopover", "id", "images", "implementation",
    "importNode", "inert", "innerHTML", "innerText", "inputEncoding", "inputMode",
    "insertAdjacentElement", "insertAdjacentHTML", "insertAdjacentText", "insertBefore",
    "isConnected", "isContentEditable", "isDefaultNamespace", "isEqualNode", "isPrototypeOf",
    "isSameNode", "lang", "lastChild", "lastElementChild", "lastModified", "length", "linkColor",
    "links", "localName", "location", "lookupNamespaceURI", "lookupPrefix", "matches", "method",
    "name", "namespaceURI", "nextElementSibling", "nextSibling", "noValidate", "nodeName",
    "nodeType", "nodeValue", "nonce", "normalize", "offsetHeight", "offsetLeft", "offsetParent",
    "offsetTop", "offsetWidth", "onabort", "onanimationcancel", "onanimationend",
    "onanimationiteration", "onanimationstart", "onauxclick", "onbeforecopy", "onbeforecut",
    "onbeforeinput", "onbeforeload", "onbeforematch", "onbeforepaste", "onbeforetoggle", "onblur",
    "oncancel", "oncanplay", "oncanplaythrough", "onchange", "onclick", "onclose", "oncommand",
    "oncontentvisibilityautostatechange", "oncontextmenu", "oncopy", "oncuechange", "oncut",
    "ondblclick", "ondrag", "ondragend", "ondragenter", "ondragleave", "ondragover", "ondragstart",
    "ondrop", "ondurationchange", "onemptied", "onended", "onerror", "onfocus", "onfocusin",
    "onfocusout", "onformdata", "onfullscreenchange", "onfullscreenerror", "ongotpointercapture",
    "oninput", "oninvalid", "onkeydown", "onkeypress", "onkeyup", "onload", "onloadeddata",
    "onloadedmetadata", "onloadstart", "onlostpointercapture", "onmousedown", "onmouseenter",
    "onmouseleave", "onmousemove", "onmouseout", "onmouseover", "onmouseup", "onmousewheel",
    "onpaste", "onpause", "onplay", "onplaying", "onpointercancel", "onpointerdown",
    "onpointerenter", "onpointerleave", "onpointerlockchange", "onpointerlockerror",
    "onpointermove", "onpointerout", "onpointerover", "onpointerup", "onprogress", "onratechange",
    "onreadystatechange", "onreset", "onresize", "onscroll", "onscrollend",
    "onsecuritypolicyviolation", "onseeked", "onseeking", "onselect", "onselectionchange",
    "onselectstart", "onslotchange", "onstalled", "onsubmit", "onsuspend", "ontimeupdate",
    "ontoggle", "ontouchcancel", "ontouchend", "ontouchforcechange", "ontouchmove", "ontouchstart",
    "ontransitioncancel", "ontransitionend", "ontransitionrun", "ontransitionstart",
    "onvisibilitychange", "onvolumechange", "onwaiting", "onwebkitanimationend",
    "onwebkitanimationiteration", "onwebkitanimationstart",
    "onwebkitcurrentplaybacktargetiswirelesschanged", "onwebkitfullscreenchange",
    "onwebkitfullscreenerror", "onwebkitmouseforcechanged", "onwebkitmouseforcedown",
    "onwebkitmouseforceup", "onwebkitmouseforcewillbegin", "onwebkitneedkey",
    "onwebkitplaybacktargetavailabilitychanged", "onwebkitpresentationmodechanged",
    "onwebkittransitionend", "onwheel", "open", "outerHTML", "outerText", "ownerDocument",
    "parentElement", "parentNode", "part", "pictureInPictureElement", "pictureInPictureEnabled",
    "plugins", "pointerLockElement", "popover", "prefix", "prepend", "previousElementSibling",
    "previousSibling", "propertyIsEnumerable", "queryCommandEnabled", "queryCommandIndeterm",
    "queryCommandState", "queryCommandSupported", "queryCommandValue", "querySelector",
    "querySelectorAll", "readyState", "referrer", "rel", "relList", "releaseEvents",
    "releasePointerCapture", "remove", "removeAttribute", "removeAttributeNS",
    "removeAttributeNode", "removeChild", "removeEventListener", "replaceChild", "replaceChildren",
    "replaceWith", "reportValidity", "requestFullscreen", "requestPointerLock",
    "requestStorageAccess", "requestSubmit", "reset", "role", "rootElement", "scripts", "scroll",
    "scrollBy", "scrollHeight", "scrollIntoView", "scrollIntoViewIfNeeded", "scrollLeft",
    "scrollTo", "scrollTop", "scrollWidth", "scrollingElement", "setAttribute", "setAttributeNS",
    "setAttributeNode", "setAttributeNodeNS", "setHTMLUnsafe", "setPointerCapture", "shadowRoot",
    "showPopover", "slot", "spellcheck", "startViewTransition", "style", "styleSheets", "submit",
    "tabIndex", "tagName", "target", "textContent", "timeline", "title", "toLocaleString",
    "toString", "toggleAttribute", "togglePopover", "translate", "valueOf", "visibilityState",
    "vlinkColor", "webkitCancelFullScreen", "webkitCurrentFullScreenElement",
    "webkitExitFullscreen", "webkitFullScreenKeyboardInputAllowed", "webkitFullscreenElement",
    "webkitFullscreenEnabled", "webkitIsFullScreen", "webkitMatchesSelector",
    "webkitRequestFullScreen", "webkitRequestFullscreen", "webkitdropzone", "write", "writeln",
    "writingSuggestions", "xmlEncoding", "xmlStandalone", "xmlVersion",
];


