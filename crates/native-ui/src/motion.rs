//! Motion tokens from assets/styles/tokens.css. Apply to the element's base
//! style so both entering and leaving a state animate, including interruption.
use nsh_core::element::{StyleRefinement, Styled, reduce_motion};

pub const FAST_MS: f32 = 120.;
pub const NORMAL_MS: f32 = 200.;
pub const SLOW_MS: f32 = 350.;

fn standard(style: StyleRefinement, ms: f32) -> StyleRefinement {
    if reduce_motion() {
        style.transition_none()
    } else {
        style.transition().duration(ms).ease_bezier(0.2, 0., 0., 1.)
    }
}

pub fn fast(style: StyleRefinement) -> StyleRefinement {
    standard(style, FAST_MS)
}

pub fn normal(style: StyleRefinement) -> StyleRefinement {
    standard(style, NORMAL_MS)
}

pub fn slow(style: StyleRefinement) -> StyleRefinement {
    if reduce_motion() {
        style.transition_none()
    } else {
        style
            .transition()
            .duration(SLOW_MS)
            .ease_bezier(0.22, 1., 0.36, 1.)
    }
}
