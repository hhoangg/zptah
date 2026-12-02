//! The fixed scripts of the pointer feature (design spec sections 6.0, 6.1 and 7).
//!
//! Every one is sent with `eval --isolated` (never the page's own world), reads only the DOM, never
//! reads a field's value, never throws (a `try` returns `null`) and returns `JSON.stringify(...)`.
//! Their replies are page-controlled text and are parsed strictly in [`super::resolve`]. The
//! precedent is `FOCUS_SCRIPT`.
//!
//! Page code can shadow properties of a form (`<input name="action">`), so the helpers below read
//! DOM state through the built-in prototype getters and `getAttribute`, not through `element.x`.
use super::adapter::{format_number, PointerError};

/// Shared helpers, pasted at the start of every script body. `g` reads a built-in getter, `A` an
/// attribute, `P` the path of an element (the `tag:index#id` chain from `html`), `V` the view values.
macro_rules! js_helpers {
    () => {
        concat!(
            r#"function g(o,n){try{var d=Object.getOwnPropertyDescriptor(Element.prototype,n)||Object.getOwnPropertyDescriptor(Node.prototype,n)||Object.getOwnPropertyDescriptor(HTMLElement.prototype,n);return d&&d.get?d.get.call(o):null}catch(z){return null}}"#,
            r#"function A(e,n){return Element.prototype.getAttribute.call(e,n)}"#,
            r##"function P(e){var s=[],i,q,id;while(e&&g(e,"nodeType")===1&&s.length<40){i=1;q=e;while((q=g(q,"previousElementSibling")))i++;id=g(e,"id");s.unshift(g(e,"tagName").toLowerCase()+":"+i+(typeof id==="string"&&id?"#"+id.slice(0,40):""));e=g(e,"parentNode")}return s.join(">")}"##,
            r#"function V(){var v=window.visualViewport;return{dpr:devicePixelRatio,scale:v?v.scale:null,ol:v?v.offsetLeft:null,ot:v?v.offsetTop:null,iw:innerWidth,ih:innerHeight}}"#,
            r#"function X(e){try{var t=g(e,"innerText");return typeof t==="string"?t.replace(/\s+/g," ").trim().slice(0,80):""}catch(z){return ""}}"#,
            r#"function R(e){return Element.prototype.getBoundingClientRect.call(e)}"#,
            r#"function Z(r){return[Math.round(r.left*10)/10,Math.round(r.top*10)/10,Math.round(r.width*10)/10,Math.round(r.height*10)/10]}"#,
        )
    };
}

/// The point script, first line: the two numbers (the only part that varies). The body follows.
const POINT_HEAD: &str = "var __PT=[";

/// The fixed body of the point script, a `JSON.stringify` expression (the value `eval` returns).
/// The `shadow` flag is also set for a CLOSED shadow root, which the page does not show
/// (`elementsFromPoint` returns the host, `shadowRoot` is null and `getRootNode` is the document):
/// a custom element tag (a name with a dash, or one registered), and a nameless, textless leaf
/// with a size that has no interactive ancestor, are treated as a possible host.
/// It answers for `document.elementsFromPoint`: the top element and its nearest interactive
/// ancestor (or the interactive element it covers), the chain, the view values and the flags.
const POINT_BODY: &str = concat!(
    "JSON.stringify((function(){try{",
    js_helpers!(),
    r#"var D=document,x=__PT[0],y=__PT[1],L=Array.prototype.slice.call(Document.prototype.elementsFromPoint.call(D,x,y)),T,I=null,n,cov=false,tr=false,k;"#,
    r#"if(!L.length)return null;T=L[0];"#,
    r#"function U(h){if(h===null)return null;try{return new URL(h,g(D,"baseURI")).href}catch(z){return null}}"#,
    r#"function S(e){return /^(A|BUTTON|INPUT|SELECT|TEXTAREA|SUMMARY|OPTION|LABEL)$/.test(g(e,"tagName"))||A(e,"role")!==null||A(e,"tabindex")!==null||A(e,"onclick")!==null||A(e,"contenteditable")!==null}"#,
    r#"function F(e){try{var c=getComputedStyle(e);return c.transform!=="none"||c.perspective!=="none"||c.filter!=="none"||(c.zoom!==undefined&&c.zoom!==""&&c.zoom!=="1")}catch(z){return true}}"#,
    r#"function B(f){var b=Element.prototype.querySelector.call(f,'button:not([type]),button[type=submit],input[type=submit],input[type=image]');return b?(X(b)||A(b,"value")||A(b,"aria-label")||"").slice(0,80):null}"#,
    r#"function W(e){try{var q='input[type=file]',p=g(e,"parentNode"),l=Element.prototype.closest.call(e,"label");return/^INPUT$/i.test(g(e,"tagName"))&&A(e,"type")==="file"||!!Element.prototype.querySelector.call(e,q)||!!(p&&g(p,"nodeType")===1&&(A(p,"type")==="file"||Element.prototype.querySelector.call(p,q)))||!!(l&&Element.prototype.querySelector.call(l,q))}catch(z){return true}}"#,
    r#"function H(e){try{var t=g(e,"tagName").toLowerCase(),m=window.customElements;return t.indexOf("-")>0||!!(m&&m.get(t))}catch(z){return true}}"#,
    r#"function N(e){try{var t=g(e,"tagName").toLowerCase();if(/^(img|input|select|textarea|hr|br|svg|video|audio|canvas|progress|meter|html|body)$/.test(t))return false;var r=R(e);return r.width>=4&&r.height>=4&&!g(e,"firstElementChild")&&X(e)===""&&A(e,"aria-label")===null&&A(e,"title")===null&&A(e,"alt")===null}catch(z){return true}}"#,
    r#"function E(e){var c=getComputedStyle(e),t=g(e,"tagName").toUpperCase(),f=Element.prototype.closest.call(e,"form"),ty=A(e,"type"),tx=X(e);if(!tx&&t==="INPUT"&&/^(submit|button|reset)$/.test(ty||""))tx=(A(e,"value")||"").slice(0,80);return{tag:t,role:A(e,"role"),label:A(e,"aria-label"),text:tx,type:ty,ac:A(e,"autocomplete"),name:A(e,"name"),href:U(A(e,"href")),target:A(e,"target"),fi:f?Array.prototype.indexOf.call(Document.prototype.querySelectorAll.call(D,"form"),f):null,fa:(f&&/^(BUTTON|INPUT)$/.test(t))?U(A(e,"formaction")!==null?A(e,"formaction"):(A(f,"action")||"")):null,sb:f?B(f):null,disabled:A(e,"disabled")!==null||A(e,"aria-disabled")==="true",ce:g(e,"isContentEditable")===true,fl:W(e),pe:c.pointerEvents,cursor:c.cursor,rect:Z(R(e)),path:P(e)}}"#,
    r#"for(n=T;n&&g(n,"nodeType")===1;n=g(n,"parentNode")){if(S(n)){I=n;break}}"#,
    r#"if(!I&&getComputedStyle(T).cursor==="pointer"){I=T;while((n=g(I,"parentNode"))&&g(n,"nodeType")===1&&getComputedStyle(n).cursor==="pointer")I=n}"#,
    r#"if(!I){for(k=1;k<L.length;k++){if(S(L[k])&&!Node.prototype.contains.call(L[k],T)){I=L[k];cov=true;break}}}"#,
    r#"for(n=T;n&&g(n,"nodeType")===1;n=g(n,"parentNode")){if(F(n)){tr=true;break}}"#,
    r#"var tg=g(T,"tagName").toUpperCase();"#,
    r#"return{pt:[x,y],view:V(),top:E(T),interactive:I?E(I):null,chain:L.slice(0,12).map(P),flags:{iframe:/^(IFRAME|FRAME|OBJECT|EMBED)$/.test(tg),shadow:!!g(T,"shadowRoot")||Node.prototype.getRootNode.call(T)!==D||H(T)||(I&&H(I))||((!I||cov)&&N(T)),canvas:tg==="CANVAS",covered:cov,transform:tr}}"#,
    "}catch(z){return null}})())"
);

/// Largest coordinate the point script accepts.
const MAX_POINT: f64 = 100_000.0;

/// The point script for a CSS point: a first line with the two numbers, then the fixed body.
pub fn point_script(x: f64, y: f64) -> Result<String, PointerError> {
    for v in [x, y] {
        if !v.is_finite() || !(0.0..=MAX_POINT).contains(&v) {
            return Err(PointerError::BadNumber(
                "a point must be a finite number from 0 to 100000".into(),
            ));
        }
    }
    Ok(format!(
        "{POINT_HEAD}{},{}];\n{POINT_BODY}",
        format_number(x)?,
        format_number(y)?
    ))
}

/// The point a legal [`point_script`] instance was built for, or `None` when the text is anything
/// else (it is rebuilt from the numbers and must be byte for byte the same).
pub fn parse_point_script(script: &str) -> Option<(f64, f64)> {
    let first = script.strip_prefix(POINT_HEAD)?.split_once("];\n")?.0;
    let (x, y) = first.split_once(',')?;
    let (x, y) = (x.parse::<f64>().ok()?, y.parse::<f64>().ok()?);
    (point_script(x, y).ok()?.as_str() == script).then_some((x, y))
}

/// Spec section 7: up to 80 clickable elements an accessibility snapshot does not list. Returns a
/// JSON array of `{tag, label, rect, c, path}` or `null`.
pub const CLICKABLE_SCRIPT: &str = concat!(
    "JSON.stringify((function(){try{",
    js_helpers!(),
    r#"var D=document,vw=innerWidth,vh=innerHeight,L=Document.prototype.querySelectorAll.call(D,"body *"),out=[],i,e;"#,
    r#"function N(e){return /^(A|BUTTON|INPUT|SELECT|TEXTAREA|SUMMARY)$/.test(g(e,"tagName"))||A(e,"tabindex")!==null}"#,
    r#"function K(e){for(var n=e;n&&g(n,"nodeType")===1;n=g(n,"parentNode")){if(A(n,"role")!==null)return true;if(n!==e&&/^(A|BUTTON)$/.test(g(n,"tagName")))return true}return false}"#,
    r#"for(i=0;i<L.length&&i<4000&&out.length<80;i++){e=L[i];var t=g(e,"tagName"),c=getComputedStyle(e),r=R(e),p;"#,
    r#"if(r.width<4||r.height<4||r.bottom<=0||r.right<=0||r.top>=vh||r.left>=vw||c.visibility!=="visible"||parseFloat(c.opacity)===0)continue;"#,
    r#"if(N(e)||K(e))continue;"#,
    r#"var oc=A(e,"onclick")!==null,cp=c.cursor==="pointer",bg=/^(DIV|SPAN|LI|IMG|SVG)$/.test(t.toUpperCase())&&c.backgroundImage!=="none";"#,
    r#"if(!(oc||cp||bg))continue;"#,
    r#"p=g(e,"parentNode");if(cp&&!oc&&!bg&&p&&g(p,"nodeType")===1&&getComputedStyle(p).cursor==="pointer")continue;"#,
    r#"var l=Math.max(r.left,0),tp=Math.max(r.top,0),rr=Math.min(r.right,vw-1),bb=Math.min(r.bottom,vh-1);"#,
    r#"out.push({tag:t.toLowerCase(),label:(X(e)||A(e,"aria-label")||A(e,"title")||A(e,"alt")||"").slice(0,80),rect:Z(r),c:[Math.round((l+rr)/2),Math.round((tp+bb)/2)],path:P(e)})}"#,
    r#"return out}catch(z){return null}})())"#
);

/// The path of the deepest element matching `:hover`, or `null`.
pub const HOVER_SCRIPT: &str = concat!(
    "JSON.stringify((function(){try{",
    js_helpers!(),
    r#"var L=Document.prototype.querySelectorAll.call(document,":hover");return L.length?P(L[L.length-1]):null"#,
    "}catch(z){return null}})())"
);

/// Calibration probes (spec section 6.0, step 1): up to 3 plain, non interactive leaf elements, each
/// at most 120x120 CSS px and 2% of the viewport, fully visible, 40 px apart, plus the window values.
pub const PROBE_SCRIPT: &str = concat!(
    "JSON.stringify((function(){try{",
    js_helpers!(),
    r#"var D=document,vw=innerWidth,vh=innerHeight,L=Document.prototype.querySelectorAll.call(D,"body *"),out=[],boxes=[],i,j,e;"#,
    r#"function gap(a,b){return Math.max(Math.max(a.left-b.right,b.left-a.right,0),Math.max(a.top-b.bottom,b.top-a.bottom,0))}"#,
    r#"function Y(e){for(var n=e;n&&g(n,"nodeType")===1;n=g(n,"parentNode")){if(/^(A|BUTTON|LABEL|SUMMARY)$/.test(g(n,"tagName"))||A(n,"onclick")!==null||A(n,"tabindex")!==null||A(n,"role")!==null)return true}return false}"#,
    r#"for(i=0;i<L.length&&i<3000&&out.length<3;i++){e=L[i];if(g(e,"firstElementChild"))continue;"#,
    r#"if(/^(A|BUTTON|INPUT|SELECT|TEXTAREA|OPTION|LABEL|SUMMARY|IFRAME|FRAME|OBJECT|EMBED|CANVAS|VIDEO|AUDIO|SVG|BR|HR|SCRIPT|STYLE)$/.test(g(e,"tagName").toUpperCase())||Y(e))continue;"#,
    r#"var r=R(e),c=getComputedStyle(e),ok=true;"#,
    r#"if(r.width<8||r.height<8||r.width>120||r.height>120||r.width*r.height>0.02*vw*vh||r.left<0||r.top<0||r.right>vw||r.bottom>vh)continue;"#,
    r#"if(c.visibility!=="visible"||parseFloat(c.opacity)===0||c.cursor==="pointer"||c.pointerEvents==="none")continue;"#,
    r#"for(j=0;j<boxes.length;j++){if(gap(r,boxes[j])<40)ok=false}if(!ok)continue;"#,
    r#"var cx=r.left+r.width/2,cy=r.top+r.height/2;if(Document.prototype.elementFromPoint.call(D,cx,cy)!==e)continue;"#,
    r#"boxes.push(r);out.push({path:P(e),rect:Z(r),c:[Math.round(cx*10)/10,Math.round(cy*10)/10]})}"#,
    r#"return{probes:out,win:{sx:screenX,sy:screenY,ow:outerWidth,oh:outerHeight},view:V()}"#,
    "}catch(z){return null}})())"
);

/// The drag recorder (spec 6.6): installs ONCE per isolated world (a second run changes nothing)
/// capture listeners on `window` for `dragstart`, `dragenter`, `dragover`, `drop` and `dragend`.
/// Only `isTrusted` events are kept, as `{n, t, p, x, y}` (a sequence number, the type, the path of
/// the target and `clientX`, `clientY`), the last 30 in a rolling buffer, plus the latest
/// `dragstart` kept apart (`s`) so a long drag cannot push it out of the buffer. Measured on Ardia 0.7.0: during a native HTML5
/// drag `:hover` stays on `html` and Ardia answers the moves with `input_not_delivered`, but these
/// events reach the page with the CSS point that was sent. Returns `{seq}` (the number of events
/// recorded so far, the baseline a caller compares with) or `null`.
pub const DRAG_RECORDER_SCRIPT: &str = concat!(
    "JSON.stringify((function(){try{",
    js_helpers!(),
    r#"var w=window,S=w.__zd,T=["dragstart","dragenter","dragover","drop","dragend"],i;"#,
    r#"function H(ev){try{var t=ev.target;if(ev.isTrusted!==true||!t||g(t,"nodeType")!==1)return;S.n++;var o={n:S.n,t:ev.type,p:P(t),x:ev.clientX,y:ev.clientY};S.b.push(o);if(ev.type==="dragstart")S.s=o;if(S.b.length>30)S.b.shift()}catch(z){}}"#,
    r#"if(!S||typeof S.n!=="number"||!Array.isArray(S.b)){S={n:0,b:[],s:null};w.__zd=S;for(i=0;i<T.length;i++)w.addEventListener(T[i],H,true)}"#,
    r#"return{seq:S.n}"#,
    "}catch(z){return null}})())"
);

/// The events [`DRAG_RECORDER_SCRIPT`] recorded: `{seq, ev: [{n, t, p, x, y}, ...], start}` (`start`
/// the latest `dragstart`, or `null`), or `null`
/// when the recorder is not installed in this world.
pub const DRAG_EVENTS_SCRIPT: &str = concat!(
    "JSON.stringify((function(){try{",
    r#"var S=window.__zd;if(!S||typeof S.n!=="number"||!Array.isArray(S.b))return null;"#,
    r#"return{seq:S.n,ev:S.b.slice(-30),start:S.s||null}"#,
    "}catch(z){return null}})())"
);

/// The constant gate scripts of this feature. `FOCUS_SCRIPT` is added by the caller.
pub const FIXED_GATE_SCRIPTS: [&str; 5] = [
    CLICKABLE_SCRIPT,
    HOVER_SCRIPT,
    PROBE_SCRIPT,
    DRAG_RECORDER_SCRIPT,
    DRAG_EVENTS_SCRIPT,
];

/// Whether `script` is one of the fixed scripts or a legal [`point_script`] instance.
pub fn is_pointer_gate_script(script: &str) -> bool {
    FIXED_GATE_SCRIPTS.contains(&script) || parse_point_script(script).is_some()
}
