use ratatui::{style::Color, text::Line};

use super::Palette;

#[test]
fn the_fills_are_lighter_than_a_dark_background_and_darker_than_a_light_one() {
    let dark = Palette::over(Some((0, 0, 0)));
    assert_eq!(dark.band, Some(Color::Rgb(25, 25, 25)));
    assert_eq!(dark.panel, Some(Color::Rgb(10, 10, 10)));
    let light = Palette::over(Some((255, 255, 255)));
    assert_eq!(light.band, Some(Color::Rgb(239, 239, 239)));
    assert_eq!(Palette::over(None), Palette::default());
}

#[test]
fn a_block_fills_its_width_after_a_bar_between_two_edges() {
    let palette = Palette::over(Some((0, 0, 0)));
    let block = palette.block(vec![Line::raw("ab")], 6);
    let shown: Vec<_> = block.iter().map(ToString::to_string).collect();
    assert_eq!(shown, ["▌     ", "▌ ab  ", "▌     "]);
    let filled = |block: &[Line]| {
        (block.iter().flat_map(|line| &line.spans)).all(|span| span.style.bg.is_some())
    };
    assert!(filled(&block));
    let bare = Palette::default().block(vec![Line::raw("ab")], 6);
    assert_eq!(bare.len(), 3);
    assert!(!filled(&bare));
}
