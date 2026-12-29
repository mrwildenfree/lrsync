//! Derived lyric text and explicit timing for the words query.
use super::{
    json::{jq, metadata_json, row_json},
    ordered_segments, visit_sync_bindings, voices, word_spans, Document, Layer, SyncBinding,
};
use std::fmt::Write;

/// Serialize the words view of a validated document as JSON with one final LF.
pub fn words(document: &Document) -> String {
    let version = document.header.strip_prefix("lrsync v").unwrap();
    let mut out = format!(
        "{{\"version\":{},\"meta\":{},\"tempo\":[",
        jq(version),
        metadata_json(document)
    );
    for (index, tempo) in document.tempos.values().enumerate() {
        comma(&mut out, index);
        out.push_str(&row_json(&tempo.row));
    }
    out.push_str("],\"sections\":[");
    for (index, (id, _)) in document.sections.iter().enumerate() {
        comma(&mut out, index);
        out.push_str(&jq(id));
    }
    out.push(']');
    let voice_view = document.voice_data.as_ref().map(|data| {
        let view = voices::View::new(document, data);
        view.write(document, data, &mut out);
        view.role_voices
    });
    if voice_view.is_none() && document.segments.iter().any(voices::is_call_response) {
        voices::write_call_responses(&ordered_segments(document), &mut out);
    }
    out.push_str(",\"lines\":[");

    let mut timings = Vec::with_capacity(document.lines.len());
    timings.resize_with(document.lines.len(), Vec::new);
    visit_sync_bindings(document, |binding| {
        timings[binding.line_index].push(binding);
    });
    for (line_index, (line, bindings)) in document.lines.iter().zip(timings).enumerate() {
        comma(&mut out, line_index);
        write!(
            out,
            "{{\"label\":{},\"section\":{}",
            jq(&line.label),
            jq(&document.sections[line.section_index].0)
        )
        .unwrap();
        if let Some((start, end)) = line.range() {
            write!(out, ",\"start\":{start},\"end\":{end}").unwrap();
        }
        write!(out, ",\"text\":{}", jq(&line.text)).unwrap();
        timing_status(&mut out, line.kept, line.confidence.as_deref());
        if let Some(index) = voice_view.as_ref().and_then(|view| view[line_index]) {
            write!(out, ",\"roleVoice\":{index}").unwrap();
        }
        out.push_str(",\"words\":[");

        let mut bindings = bindings.into_iter().peekable();
        for (offset, (word, start, end)) in word_spans(&line.text).enumerate() {
            comma(&mut out, offset);
            let index = offset + 1;
            write!(
                out,
                "{{\"index\":{index},\"text\":{},\"charStart\":{start},\"charEnd\":{end}",
                jq(word)
            )
            .unwrap();
            let binding = bindings.next_if(|b| (b.word, b.slice) == (index, 0));
            binding_fields(&mut out, binding);
            if let Some(ends) = document.slices.get(&(line_index, index)) {
                let mut envelopes = [None, None];
                out.push_str(",\"slices\":[");
                let mut bytes = word
                    .char_indices()
                    .map(|(byte, _)| byte)
                    .chain([word.len()]);
                let mut byte_start = bytes.next().unwrap();
                let mut scalar_start = 0;
                for (offset, &scalar_end) in ends.iter().enumerate() {
                    comma(&mut out, offset);
                    let slice = offset + 1;
                    let byte_end = bytes.nth(scalar_end - scalar_start - 1).unwrap();
                    write!(
                        out,
                        "{{\"index\":{slice},\"text\":{}",
                        jq(&word[byte_start..byte_end])
                    )
                    .unwrap();
                    let binding = bindings.next_if(|b| (b.word, b.slice) == (index, slice));
                    if let Some(binding) = &binding {
                        let envelope = &mut envelopes[usize::from(binding.parallel)];
                        envelope.get_or_insert((binding.start, binding.end)).1 = binding.end;
                    }
                    binding_fields(&mut out, binding);
                    out.push('}');
                    byte_start = byte_end;
                    scalar_start = scalar_end;
                }
                out.push(']');
                if envelopes.iter().any(Option::is_some) {
                    out.push_str(",\"sliceEnvelopes\":[");
                    for (index, (layer, (start, end))) in [Layer::Lead, Layer::Parallel]
                        .into_iter()
                        .zip(envelopes)
                        .filter_map(|(layer, envelope)| envelope.map(|range| (layer, range)))
                        .enumerate()
                    {
                        comma(&mut out, index);
                        write!(
                            out,
                            "{{\"layer\":\"{layer}\",\"start\":{start},\"end\":{end}}}"
                        )
                        .unwrap();
                    }
                    out.push(']');
                }
            }
            out.push('}');
        }
        out.push_str("]}");
    }
    out.push_str("]}\n");
    out
}

fn comma(out: &mut String, index: usize) {
    if index > 0 {
        out.push(',');
    }
}

fn timing_status(out: &mut String, kept: bool, confidence: Option<&str>) {
    if kept {
        out.push_str(",\"kept\":true");
    } else if let Some(confidence) = confidence {
        write!(out, ",\"confidence\":\"{confidence}\"").unwrap();
    }
}

fn binding_fields(out: &mut String, binding: Option<SyncBinding<'_>>) {
    if let Some(binding) = binding {
        write!(out, ",\"start\":{},\"end\":{}", binding.start, binding.end).unwrap();
        timing_status(out, binding.kept, binding.confidence);
        let layer = if binding.parallel {
            Layer::Parallel
        } else {
            Layer::Lead
        };
        write!(out, ",\"layer\":\"{layer}\"").unwrap();
    }
}
