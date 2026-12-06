//! The visual-story fixture (in `fixtures`) publishes visuals the transcript can place.

#[test]
fn the_story_answer_places_every_visual_it_publishes() {
    let rows = crate::fixtures::visual_story().rows;
    let answer: String = rows
        .iter()
        .skip_while(|row| row.role != "assistant")
        .map(|row| row.text.as_str())
        .collect();
    let mut placed = std::collections::HashSet::new();
    crate::transcript::placements(&answer, &mut placed);
    assert_eq!(placed.len(), 3);
    let mut index = 0;
    let mut published = 0;
    while index < rows.len() {
        let end = (index + 1..rows.len())
            .find(|&next| rows[next].first)
            .unwrap_or(rows.len());
        if rows[index].role == "visual" {
            let source: String = rows[index..end].iter().map(|r| r.text.as_str()).collect();
            let document: monocode_core::visual::VisualDocument =
                serde_json::from_str(&source).unwrap();
            monocode_core::visual::check(&document.source).unwrap();
            assert!(placed.contains(&document.id));
            published += 1;
        }
        index = end;
    }
    assert_eq!(published, 3);
}
