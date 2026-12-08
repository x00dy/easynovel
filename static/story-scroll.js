const scroller = document.getElementById("story-scroll");
const content = scroller?.firstElementChild;
if (!content) return;

const systemMotion = window.matchMedia("(prefers-reduced-motion: reduce)");
function reduceMotion() {
    const motion = document.documentElement.dataset.motion;
    return motion === "off" || (motion === "system" && systemMotion.matches);
}
const bottom = () => Math.max(0, scroller.scrollHeight - scroller.clientHeight);
let story = scroller.dataset.story;
let following = false;
let lastTop = scroller.scrollTop;
let frame = null;
let lastFrame = null;

function setTop(top) {
    scroller.scrollTop = top;
    lastTop = scroller.scrollTop;
}

function cancelScroll() {
    if (frame !== null) cancelAnimationFrame(frame);
    frame = null;
    lastFrame = null;
}

function onScroll() {
    if (scroller.scrollTop === lastTop) return;
    lastTop = scroller.scrollTop;
    following = bottom() - lastTop <= 2;
    cancelScroll();
}

function advance(now) {
    frame = null;
    onScroll();
    if (!following) return;

    const target = bottom();
    const remaining = target - lastTop;
    if (remaining <= 1 || reduceMotion()) {
        setTop(target);
        lastFrame = null;
        return;
    }

    // Read the latest bottom every frame so a new line can extend the same scroll.
    const elapsed = lastFrame === null ? 16 : now - lastFrame;
    lastFrame = now;
    const step = Math.max(1, remaining * (1 - Math.exp(-elapsed / 48)));
    setTop(Math.min(target, lastTop + step));
    frame = requestAnimationFrame(advance);
}

function followLatest() {
    if (!following) return;
    if (reduceMotion()) {
        cancelScroll();
        setTop(bottom());
    } else if (frame === null && bottom() - lastTop > 0) {
        frame = requestAnimationFrame(advance);
    }
}

function openStory() {
    cancelScroll();
    following = content.querySelector(".turn") !== null;
    setTop(following ? bottom() : 0);
}

openStory();
scroller.addEventListener("scroll", onScroll, { passive: true });

// Height changes capture both wrapped lines and explicit line breaks.
const size = new ResizeObserver(followLatest);
size.observe(content);
size.observe(scroller);
const state = new MutationObserver(() => {
    if (story !== scroller.dataset.story) {
        story = scroller.dataset.story;
        openStory();
    } else if (scroller.dataset.replying === "true") {
        following = true;
        followLatest();
    }
});
state.observe(scroller, { attributeFilter: ["data-story", "data-replying"] });

try {
    await dioxus.recv();
} finally {
    cancelScroll();
    size.disconnect();
    state.disconnect();
    scroller.removeEventListener("scroll", onScroll);
}
