//! The tags, attributes, values and entities HTML has, for the extensions whose
//! languages hold markup: what is listed without a language server, and what
//! JSX calls the same attribute.

pub const TAGS: &[&str] = &[
    "a", "abbr", "address", "area", "article", "aside", "audio", "b", "base", "bdi", "bdo", "blockquote", "body",
    "br", "button", "canvas", "caption", "cite", "code", "col", "colgroup", "data", "datalist", "dd", "del",
    "details", "dfn", "dialog", "div", "dl", "dt", "em", "embed", "fieldset", "figcaption", "figure", "footer",
    "form", "h1", "h2", "h3", "h4", "h5", "h6", "head", "header", "hgroup", "hr", "html", "i", "iframe", "img",
    "input", "ins", "kbd", "label", "legend", "li", "link", "main", "map", "mark", "menu", "meta", "meter", "nav",
    "noscript", "object", "ol", "optgroup", "option", "output", "p", "picture", "pre", "progress", "q", "rp", "rt",
    "ruby", "s", "samp", "script", "search", "section", "select", "slot", "small", "source", "span", "strong",
    "style", "sub", "summary", "sup", "table", "tbody", "td", "template", "textarea", "tfoot", "th", "thead",
    "time", "title", "tr", "track", "u", "ul", "var", "video", "wbr",
];

/// The elements drawn in an `<svg>`.
const SVG_TAGS: &[&str] = &[
    "svg", "circle", "clipPath", "defs", "ellipse", "filter", "foreignObject", "g", "image", "line",
    "linearGradient", "marker", "mask", "path", "pattern", "polygon", "polyline", "radialGradient", "rect", "stop",
    "symbol", "text", "textPath", "tspan", "use",
];

/// Elements with no end tag.
pub const VOID_TAGS: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr",
];

/// Attributes that mean something by being there.
const BOOLEANS: &[&str] = &[
    "allowfullscreen", "async", "autofocus", "autoplay", "checked", "controls", "default", "defer", "disabled",
    "formnovalidate", "hidden", "inert", "ismap", "itemscope", "loop", "multiple", "muted", "nomodule",
    "novalidate", "open", "playsinline", "readonly", "required", "reversed", "selected",
];

/// The attributes every element takes.
const GLOBAL_ATTRIBUTES: &[&str] = &[
    "accesskey", "autocapitalize", "autofocus", "class", "contenteditable", "dir", "draggable", "enterkeyhint",
    "hidden", "id", "inert", "inputmode", "is", "itemid", "itemprop", "itemref", "itemscope", "itemtype", "lang",
    "nonce", "popover", "role", "slot", "spellcheck", "style", "tabindex", "title", "translate", "aria-label",
    "aria-labelledby", "aria-describedby", "aria-hidden", "aria-expanded", "aria-controls", "aria-current",
    "aria-live", "aria-disabled", "aria-checked", "aria-selected", "aria-pressed", "onblur", "onchange", "onclick",
    "oncontextmenu", "ondblclick", "ondrag", "ondragend", "ondragenter", "ondragleave", "ondragover",
    "ondragstart", "ondrop", "onerror", "onfocus", "oninput", "oninvalid", "onkeydown", "onkeyup", "onload",
    "onmousedown", "onmouseenter", "onmouseleave", "onmousemove", "onmouseout", "onmouseover", "onmouseup",
    "onpaste", "onpointerdown", "onpointermove", "onpointerup", "onreset", "onscroll", "onselect", "onsubmit",
    "ontouchend", "ontouchmove", "ontouchstart", "onwheel",
];

/// The attributes of one element.
const ATTRIBUTES: &[(&str, &[&str])] = &[
    ("a", &["href", "target", "rel", "download", "hreflang", "ping", "referrerpolicy", "type"]),
    ("area", &["alt", "coords", "shape", "href", "target", "rel", "download", "referrerpolicy"]),
    ("audio", &["src", "autoplay", "controls", "crossorigin", "loop", "muted", "preload"]),
    ("base", &["href", "target"]),
    ("blockquote", &["cite"]),
    ("button", &["type", "disabled", "form", "formaction", "formenctype", "formmethod", "formnovalidate", "formtarget", "name", "popovertarget", "popovertargetaction", "value"]),
    ("canvas", &["width", "height"]),
    ("col", &["span"]),
    ("colgroup", &["span"]),
    ("data", &["value"]),
    ("del", &["cite", "datetime"]),
    ("details", &["open", "name"]),
    ("dialog", &["open"]),
    ("embed", &["src", "type", "width", "height"]),
    ("fieldset", &["disabled", "form", "name"]),
    ("form", &["action", "method", "accept-charset", "autocomplete", "enctype", "name", "novalidate", "rel", "target"]),
    ("html", &["xmlns"]),
    ("iframe", &["src", "srcdoc", "name", "allow", "allowfullscreen", "width", "height", "loading", "referrerpolicy", "sandbox"]),
    ("img", &["src", "alt", "width", "height", "srcset", "sizes", "loading", "decoding", "crossorigin", "fetchpriority", "ismap", "referrerpolicy", "usemap"]),
    ("input", &["type", "name", "value", "placeholder", "required", "disabled", "checked", "readonly", "accept", "alt", "autocomplete", "capture", "form", "formaction", "formenctype", "formmethod", "formnovalidate", "formtarget", "height", "list", "max", "maxlength", "min", "minlength", "multiple", "pattern", "popovertarget", "popovertargetaction", "size", "src", "step", "width"]),
    ("ins", &["cite", "datetime"]),
    ("label", &["for"]),
    ("li", &["value"]),
    ("link", &["rel", "href", "as", "crossorigin", "disabled", "fetchpriority", "hreflang", "imagesizes", "imagesrcset", "integrity", "media", "referrerpolicy", "sizes", "type"]),
    ("map", &["name"]),
    ("meta", &["name", "content", "charset", "http-equiv", "media", "property"]),
    ("meter", &["value", "min", "max", "low", "high", "optimum"]),
    ("object", &["data", "type", "name", "form", "width", "height"]),
    ("ol", &["reversed", "start", "type"]),
    ("optgroup", &["label", "disabled"]),
    ("option", &["value", "label", "selected", "disabled"]),
    ("output", &["for", "form", "name"]),
    ("param", &["name", "value"]),
    ("progress", &["value", "max"]),
    ("q", &["cite"]),
    ("script", &["src", "type", "async", "defer", "crossorigin", "fetchpriority", "integrity", "nomodule", "referrerpolicy"]),
    ("select", &["name", "disabled", "required", "multiple", "autocomplete", "form", "size"]),
    ("slot", &["name"]),
    ("source", &["src", "srcset", "type", "media", "sizes", "width", "height"]),
    ("style", &["media"]),
    ("td", &["colspan", "rowspan", "headers"]),
    ("textarea", &["name", "rows", "cols", "placeholder", "required", "disabled", "readonly", "autocomplete", "dirname", "form", "maxlength", "minlength", "wrap"]),
    ("th", &["colspan", "rowspan", "scope", "headers", "abbr"]),
    ("time", &["datetime"]),
    ("track", &["src", "kind", "label", "srclang", "default"]),
    ("video", &["src", "poster", "width", "height", "autoplay", "controls", "crossorigin", "loop", "muted", "playsinline", "preload"]),
];

/// The values of an attribute; one that depends on the element names it too.
const VALUES: &[(&str, &[&str])] = &[
    ("type of input", &["button", "checkbox", "color", "date", "datetime-local", "email", "file", "hidden", "image", "month", "number", "password", "radio", "range", "reset", "search", "submit", "tel", "text", "time", "url", "week"]),
    ("type of button", &["button", "reset", "submit"]),
    ("type of script", &["module", "importmap"]),
    ("method", &["get", "post", "dialog"]),
    ("target", &["_blank", "_parent", "_self", "_top"]),
    ("rel", &["alternate", "canonical", "icon", "manifest", "modulepreload", "nofollow", "noopener", "noreferrer", "preconnect", "prefetch", "preload", "stylesheet"]),
    ("dir", &["ltr", "rtl", "auto"]),
    ("loading", &["eager", "lazy"]),
    ("decoding", &["async", "auto", "sync"]),
    ("preload", &["auto", "metadata", "none"]),
    ("inputmode", &["none", "text", "decimal", "numeric", "tel", "search", "email", "url"]),
    ("autocomplete", &["on", "off", "name", "email", "username", "new-password", "current-password", "one-time-code", "organization", "street-address", "postal-code", "country", "tel", "url"]),
    ("scope", &["col", "row", "colgroup", "rowgroup"]),
    ("enctype", &["application/x-www-form-urlencoded", "multipart/form-data", "text/plain"]),
    ("crossorigin", &["anonymous", "use-credentials"]),
    ("draggable", &["true", "false"]),
    ("contenteditable", &["true", "false", "plaintext-only"]),
    ("spellcheck", &["true", "false"]),
    ("aria-hidden", &["true", "false"]),
    ("aria-expanded", &["true", "false"]),
    ("aria-live", &["off", "polite", "assertive"]),
    ("aria-current", &["page", "step", "location", "date", "time", "true", "false"]),
    ("fetchpriority", &["high", "low", "auto"]),
    ("as", &["font", "image", "script", "style", "fetch", "document"]),
    ("http-equiv", &["content-security-policy", "content-type", "default-style", "refresh", "x-ua-compatible"]),
    ("role", &["alert", "alertdialog", "application", "article", "banner", "button", "cell", "checkbox", "columnheader", "combobox", "complementary", "contentinfo", "dialog", "document", "feed", "figure", "form", "grid", "gridcell", "group", "heading", "img", "link", "list", "listbox", "listitem", "log", "main", "marquee", "math", "menu", "menubar", "menuitem", "menuitemcheckbox", "menuitemradio", "navigation", "none", "note", "option", "presentation", "progressbar", "radio", "radiogroup", "region", "row", "rowgroup", "rowheader", "scrollbar", "search", "searchbox", "separator", "slider", "spinbutton", "status", "switch", "tab", "table", "tablist", "tabpanel", "term", "textbox", "timer", "toolbar", "tooltip", "tree", "treegrid", "treeitem"]),
];

/// Attributes that JSX spells in another way.
const IN_JSX: &[(&str, &str)] = &[
    ("accept-charset", "acceptCharset"),
    ("accesskey", "accessKey"),
    ("allowfullscreen", "allowFullScreen"),
    ("autocapitalize", "autoCapitalize"),
    ("autocomplete", "autoComplete"),
    ("autofocus", "autoFocus"),
    ("autoplay", "autoPlay"),
    ("class", "className"),
    ("colspan", "colSpan"),
    ("contenteditable", "contentEditable"),
    ("crossorigin", "crossOrigin"),
    ("datetime", "dateTime"),
    ("enctype", "encType"),
    ("enterkeyhint", "enterKeyHint"),
    ("fetchpriority", "fetchPriority"),
    ("for", "htmlFor"),
    ("formaction", "formAction"),
    ("formenctype", "formEncType"),
    ("formmethod", "formMethod"),
    ("formnovalidate", "formNoValidate"),
    ("formtarget", "formTarget"),
    ("hreflang", "hrefLang"),
    ("http-equiv", "httpEquiv"),
    ("imagesizes", "imageSizes"),
    ("imagesrcset", "imageSrcSet"),
    ("inputmode", "inputMode"),
    ("itemid", "itemID"),
    ("itemprop", "itemProp"),
    ("itemref", "itemRef"),
    ("itemscope", "itemScope"),
    ("itemtype", "itemType"),
    ("maxlength", "maxLength"),
    ("minlength", "minLength"),
    ("nomodule", "noModule"),
    ("novalidate", "noValidate"),
    ("oncontextmenu", "onContextMenu"),
    ("ondblclick", "onDoubleClick"),
    ("ondragend", "onDragEnd"),
    ("ondragenter", "onDragEnter"),
    ("ondragleave", "onDragLeave"),
    ("ondragover", "onDragOver"),
    ("ondragstart", "onDragStart"),
    ("onkeydown", "onKeyDown"),
    ("onkeyup", "onKeyUp"),
    ("onmousedown", "onMouseDown"),
    ("onmouseenter", "onMouseEnter"),
    ("onmouseleave", "onMouseLeave"),
    ("onmousemove", "onMouseMove"),
    ("onmouseout", "onMouseOut"),
    ("onmouseover", "onMouseOver"),
    ("onmouseup", "onMouseUp"),
    ("onpointerdown", "onPointerDown"),
    ("onpointermove", "onPointerMove"),
    ("onpointerup", "onPointerUp"),
    ("ontouchend", "onTouchEnd"),
    ("ontouchmove", "onTouchMove"),
    ("ontouchstart", "onTouchStart"),
    ("playsinline", "playsInline"),
    ("popovertarget", "popoverTarget"),
    ("popovertargetaction", "popoverTargetAction"),
    ("readonly", "readOnly"),
    ("referrerpolicy", "referrerPolicy"),
    ("rowspan", "rowSpan"),
    ("spellcheck", "spellCheck"),
    ("srcdoc", "srcDoc"),
    ("srclang", "srcLang"),
    ("srcset", "srcSet"),
    ("tabindex", "tabIndex"),
    ("usemap", "useMap"),
];

/// The entities of HTML 4, which JSX knows too, and what each stands for.
pub const ENTITIES: &[(&str, char)] = &[
    ("Aacute", 'Á'), ("aacute", 'á'), ("Acirc", 'Â'), ("acirc", 'â'), ("acute", '´'), ("AElig", 'Æ'),
    ("aelig", 'æ'), ("Agrave", 'À'), ("agrave", 'à'), ("alefsym", 'ℵ'), ("Alpha", 'Α'), ("alpha", 'α'),
    ("amp", '&'), ("and", '∧'), ("ang", '∠'), ("apos", '\''), ("Aring", 'Å'), ("aring", 'å'), ("asymp", '≈'),
    ("Atilde", 'Ã'), ("atilde", 'ã'), ("Auml", 'Ä'), ("auml", 'ä'), ("bdquo", '„'), ("Beta", 'Β'), ("beta", 'β'),
    ("brvbar", '¦'), ("bull", '•'), ("cap", '∩'), ("Ccedil", 'Ç'), ("ccedil", 'ç'), ("cedil", '¸'), ("cent", '¢'),
    ("Chi", 'Χ'), ("chi", 'χ'), ("circ", 'ˆ'), ("clubs", '♣'), ("cong", '≅'), ("copy", '©'), ("crarr", '↵'),
    ("cup", '∪'), ("curren", '¤'), ("Dagger", '‡'), ("dagger", '†'), ("dArr", '⇓'), ("darr", '↓'), ("deg", '°'),
    ("Delta", 'Δ'), ("delta", 'δ'), ("diams", '♦'), ("divide", '÷'), ("Eacute", 'É'), ("eacute", 'é'),
    ("Ecirc", 'Ê'), ("ecirc", 'ê'), ("Egrave", 'È'), ("egrave", 'è'), ("empty", '∅'), ("emsp", '\u{2003}'),
    ("ensp", '\u{2002}'), ("Epsilon", 'Ε'), ("epsilon", 'ε'), ("equiv", '≡'), ("Eta", 'Η'), ("eta", 'η'),
    ("ETH", 'Ð'), ("eth", 'ð'), ("Euml", 'Ë'), ("euml", 'ë'), ("euro", '€'), ("exist", '∃'), ("fnof", 'ƒ'),
    ("forall", '∀'), ("frac12", '½'), ("frac14", '¼'), ("frac34", '¾'), ("frasl", '⁄'), ("Gamma", 'Γ'),
    ("gamma", 'γ'), ("ge", '≥'), ("gt", '>'), ("hArr", '⇔'), ("harr", '↔'), ("hearts", '♥'), ("hellip", '…'),
    ("Iacute", 'Í'), ("iacute", 'í'), ("Icirc", 'Î'), ("icirc", 'î'), ("iexcl", '¡'), ("Igrave", 'Ì'),
    ("igrave", 'ì'), ("image", 'ℑ'), ("infin", '∞'), ("int", '∫'), ("Iota", 'Ι'), ("iota", 'ι'), ("iquest", '¿'),
    ("isin", '∈'), ("Iuml", 'Ï'), ("iuml", 'ï'), ("Kappa", 'Κ'), ("kappa", 'κ'), ("Lambda", 'Λ'), ("lambda", 'λ'),
    ("lang", '〈'), ("laquo", '«'), ("lArr", '⇐'), ("larr", '←'), ("lceil", '⌈'), ("ldquo", '“'), ("le", '≤'),
    ("lfloor", '⌊'), ("lowast", '∗'), ("loz", '◊'), ("lrm", '\u{200e}'), ("lsaquo", '‹'), ("lsquo", '‘'),
    ("lt", '<'), ("macr", '¯'), ("mdash", '—'), ("micro", 'µ'), ("middot", '·'), ("minus", '−'), ("Mu", 'Μ'),
    ("mu", 'μ'), ("nabla", '∇'), ("nbsp", '\u{a0}'), ("ndash", '–'), ("ne", '≠'), ("ni", '∋'), ("not", '¬'),
    ("notin", '∉'), ("nsub", '⊄'), ("Ntilde", 'Ñ'), ("ntilde", 'ñ'), ("Nu", 'Ν'), ("nu", 'ν'), ("Oacute", 'Ó'),
    ("oacute", 'ó'), ("Ocirc", 'Ô'), ("ocirc", 'ô'), ("OElig", 'Œ'), ("oelig", 'œ'), ("Ograve", 'Ò'),
    ("ograve", 'ò'), ("oline", '‾'), ("Omega", 'Ω'), ("omega", 'ω'), ("Omicron", 'Ο'), ("omicron", 'ο'),
    ("oplus", '⊕'), ("or", '∨'), ("ordf", 'ª'), ("ordm", 'º'), ("Oslash", 'Ø'), ("oslash", 'ø'), ("Otilde", 'Õ'),
    ("otilde", 'õ'), ("otimes", '⊗'), ("Ouml", 'Ö'), ("ouml", 'ö'), ("para", '¶'), ("part", '∂'), ("permil", '‰'),
    ("perp", '⊥'), ("Phi", 'Φ'), ("phi", 'φ'), ("Pi", 'Π'), ("pi", 'π'), ("piv", 'ϖ'), ("plusmn", '±'),
    ("pound", '£'), ("Prime", '″'), ("prime", '′'), ("prod", '∏'), ("prop", '∝'), ("Psi", 'Ψ'), ("psi", 'ψ'),
    ("quot", '"'), ("radic", '√'), ("rang", '〉'), ("raquo", '»'), ("rArr", '⇒'), ("rarr", '→'), ("rceil", '⌉'),
    ("rdquo", '”'), ("real", 'ℜ'), ("reg", '®'), ("rfloor", '⌋'), ("Rho", 'Ρ'), ("rho", 'ρ'), ("rlm", '\u{200f}'),
    ("rsaquo", '›'), ("rsquo", '’'), ("sbquo", '‚'), ("Scaron", 'Š'), ("scaron", 'š'), ("sdot", '⋅'),
    ("sect", '§'), ("shy", '\u{ad}'), ("Sigma", 'Σ'), ("sigma", 'σ'), ("sigmaf", 'ς'), ("sim", '∼'),
    ("spades", '♠'), ("sub", '⊂'), ("sube", '⊆'), ("sum", '∑'), ("sup", '⊃'), ("sup1", '¹'), ("sup2", '²'),
    ("sup3", '³'), ("supe", '⊇'), ("szlig", 'ß'), ("Tau", 'Τ'), ("tau", 'τ'), ("there4", '∴'), ("Theta", 'Θ'),
    ("theta", 'θ'), ("thetasym", 'ϑ'), ("thinsp", '\u{2009}'), ("THORN", 'Þ'), ("thorn", 'þ'), ("tilde", '˜'),
    ("times", '×'), ("trade", '™'), ("Uacute", 'Ú'), ("uacute", 'ú'), ("uArr", '⇑'), ("uarr", '↑'), ("Ucirc", 'Û'),
    ("ucirc", 'û'), ("Ugrave", 'Ù'), ("ugrave", 'ù'), ("uml", '¨'), ("upsih", 'ϒ'), ("Upsilon", 'Υ'),
    ("upsilon", 'υ'), ("Uuml", 'Ü'), ("uuml", 'ü'), ("weierp", '℘'), ("Xi", 'Ξ'), ("xi", 'ξ'), ("Yacute", 'Ý'),
    ("yacute", 'ý'), ("yen", '¥'), ("Yuml", 'Ÿ'), ("yuml", 'ÿ'), ("Zeta", 'Ζ'), ("zeta", 'ζ'), ("zwj", '\u{200d}'),
    ("zwnj", '\u{200c}'),
];

pub fn is_tag(name: &str) -> bool {
    TAGS.contains(&name) || SVG_TAGS.contains(&name)
}

pub fn is_boolean(attribute: &str) -> bool {
    BOOLEANS.contains(&attribute)
}

fn listed(table: &[(&str, &'static [&'static str])], key: &str) -> &'static [&'static str] {
    table.iter().find(|(known, _)| *known == key).map_or(&[], |(_, names)| names)
}

/// The attributes the element `tag` takes, its own first.
pub fn attributes_of(tag: &str) -> impl Iterator<Item = &'static str> {
    listed(ATTRIBUTES, tag).iter().chain(GLOBAL_ATTRIBUTES).copied()
}

/// The values `attribute` of the element `tag` takes, where they are few.
pub fn values_of(tag: &str, attribute: &str) -> &'static [&'static str] {
    let own = listed(VALUES, &format!("{attribute} of {tag}"));
    if own.is_empty() { listed(VALUES, attribute) } else { own }
}

/// The name of an HTML attribute in JSX: `className` for `class`.
pub fn in_jsx(attribute: &str) -> String {
    if let Some((_, name)) = IN_JSX.iter().find(|(html, _)| *html == attribute) {
        return (*name).to_string();
    }
    match attribute.strip_prefix("on") {
        Some(event) if GLOBAL_ATTRIBUTES.contains(&attribute) => format!("on{}{}", event[..1].to_uppercase(), &event[1..]),
        _ => attribute.to_string(),
    }
}

#[cfg(test)]
#[path = "html_names_test.rs"]
mod html_names_test;
