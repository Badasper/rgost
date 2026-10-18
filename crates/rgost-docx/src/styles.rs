//! `word/styles.xml`: оформление по профилю ГОСТ стилями Word.

use rgost_core::{Profile, Pt};

use crate::xml::{Twips, half_points};

/// Основной шрифт; если его нет в системе, Word возьмёт метрически совместимый
/// Times New Roman (см. `fontTable.xml`).
pub const FONT: &str = "PT Astra Serif";

/// Стили документа.
pub fn styles(p: &Profile) -> String {
    let body = half_points(p.font.body_size);
    let small = half_points(p.font.small_size);
    let h1 = half_points(p.font.section_heading_size);
    let h2 = half_points(p.font.subsection_heading_size);
    let indent = Twips::from(p.text.paragraph_indent).0;
    // Межстрочный интервал в 240-х долях одинарного: 1,5 → 360.
    let line = (p.text.line_spacing * 240.0).round() as i64;
    let spacing = Twips::from(p.headings.spacing).0;
    let heading = |id: &str, name: &str, level: u8, size: i64| {
        format!(
            r#"<w:style w:type="paragraph" w:styleId="{id}"><w:name w:val="{name}"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/>
<w:pPr><w:keepNext/><w:keepLines/><w:suppressAutoHyphens/><w:spacing w:before="{spacing}" w:after="{spacing}"/><w:jc w:val="left"/><w:outlineLvl w:val="{level}"/></w:pPr>
<w:rPr><w:b/><w:sz w:val="{size}"/><w:szCs w:val="{size}"/></w:rPr></w:style>"#
        )
    };
    let mono = half_points(Pt(p.font.small_size.0 - 1.0));
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:docDefaults>
<w:rPrDefault><w:rPr><w:rFonts w:ascii="{FONT}" w:hAnsi="{FONT}" w:cs="{FONT}" w:eastAsia="{FONT}"/><w:sz w:val="{body}"/><w:szCs w:val="{body}"/><w:lang w:val="ru-RU" w:eastAsia="ru-RU" w:bidi="ar-SA"/></w:rPr></w:rPrDefault>
<w:pPrDefault><w:pPr><w:spacing w:before="0" w:after="0" w:line="{line}" w:lineRule="auto"/></w:pPr></w:pPrDefault>
</w:docDefaults>
<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/>
<w:pPr><w:ind w:firstLine="{indent}"/><w:jc w:val="both"/></w:pPr></w:style>
{h1s}
{h2s}
{h3s}
<w:style w:type="paragraph" w:styleId="Unnumbered"><w:name w:val="Заголовок без номера"/><w:basedOn w:val="Heading1"/><w:next w:val="Normal"/><w:qFormat/>
<w:pPr><w:ind w:firstLine="0"/><w:jc w:val="center"/></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="AppendixHeading"><w:name w:val="Заголовок приложения"/><w:basedOn w:val="Heading1"/><w:next w:val="Normal"/><w:qFormat/>
<w:pPr><w:pageBreakBefore/><w:ind w:firstLine="0"/><w:jc w:val="center"/></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="TableCaption"><w:name w:val="Наименование таблицы"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/>
<w:pPr><w:keepNext/><w:ind w:firstLine="0"/><w:jc w:val="left"/></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="FigureCaption"><w:name w:val="Наименование рисунка"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/>
<w:pPr><w:ind w:firstLine="0"/><w:jc w:val="center"/></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="Figure"><w:name w:val="Рисунок"/><w:basedOn w:val="Normal"/>
<w:pPr><w:keepNext/><w:spacing w:before="120"/><w:ind w:firstLine="0"/><w:jc w:val="center"/></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="Formula"><w:name w:val="Формула"/><w:basedOn w:val="Normal"/>
<w:pPr><w:tabs><w:tab w:val="center" w:pos="{center}"/><w:tab w:val="right" w:pos="{right}"/></w:tabs><w:ind w:firstLine="0"/><w:jc w:val="left"/></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="TableText"><w:name w:val="Текст таблицы"/><w:basedOn w:val="Normal"/>
<w:pPr><w:spacing w:line="240" w:lineRule="auto"/><w:ind w:firstLine="0"/><w:jc w:val="left"/></w:pPr><w:rPr><w:sz w:val="{small}"/><w:szCs w:val="{small}"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Note"><w:name w:val="Примечание"/><w:basedOn w:val="Normal"/><w:rPr><w:sz w:val="{small}"/><w:szCs w:val="{small}"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="NoIndent"><w:name w:val="Без отступа"/><w:basedOn w:val="Normal"/><w:pPr><w:ind w:firstLine="0"/></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="Code"><w:name w:val="Код"/><w:basedOn w:val="Normal"/>
<w:pPr><w:spacing w:line="240" w:lineRule="auto"/><w:ind w:firstLine="0"/><w:jc w:val="left"/></w:pPr><w:rPr><w:rFonts w:ascii="Courier New" w:hAnsi="Courier New" w:cs="Courier New"/><w:sz w:val="{mono}"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Stamp"><w:name w:val="Основная надпись"/><w:basedOn w:val="Normal"/>
<w:pPr><w:spacing w:line="240" w:lineRule="auto"/><w:ind w:firstLine="0"/><w:jc w:val="center"/></w:pPr><w:rPr><w:sz w:val="14"/><w:szCs w:val="14"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="TitleText"><w:name w:val="Титульный лист"/><w:basedOn w:val="Normal"/>
<w:pPr><w:ind w:firstLine="0"/><w:jc w:val="center"/></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="FootnoteText"><w:name w:val="footnote text"/><w:basedOn w:val="Normal"/>
<w:pPr><w:spacing w:line="240" w:lineRule="auto"/><w:jc w:val="left"/></w:pPr><w:rPr><w:sz w:val="{small}"/><w:szCs w:val="{small}"/></w:rPr></w:style>
<w:style w:type="character" w:styleId="FootnoteReference"><w:name w:val="footnote reference"/><w:rPr><w:vertAlign w:val="superscript"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="TOC1"><w:name w:val="toc 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/>
<w:pPr><w:tabs><w:tab w:val="right" w:leader="dot" w:pos="{right}"/></w:tabs><w:ind w:firstLine="0"/><w:jc w:val="left"/></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="TOC2"><w:name w:val="toc 2"/><w:basedOn w:val="TOC1"/><w:pPr><w:ind w:left="284"/></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="TOC3"><w:name w:val="toc 3"/><w:basedOn w:val="TOC1"/><w:pPr><w:ind w:left="567"/></w:pPr></w:style>
<w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/><w:tblPr><w:tblInd w:w="0" w:type="dxa"/><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="85" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="85" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style>
</w:styles>"#,
        h1s = heading("Heading1", "heading 1", 0, h1),
        h2s = heading("Heading2", "heading 2", 1, h2),
        h3s = heading("Heading3", "heading 3", 2, body),
        center = text_width_twips(p) / 2,
        right = text_width_twips(p),
    )
}

/// Ширина набора в твипах: лист минус поля с рамкой.
pub fn text_width_twips(p: &Profile) -> i64 {
    let mm = p.page.width.0 - p.frame.left.0 - p.frame.right.0 - 2.0 * p.text.inset_horizontal.0;
    crate::xml::tw(mm)
}

/// Таблица шрифтов: замена PT Astra Serif на Times New Roman при отсутствии.
pub fn font_table() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:fonts xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:font w:name="{FONT}"><w:altName w:val="Times New Roman"/><w:charset w:val="CC"/><w:family w:val="roman"/><w:pitch w:val="variable"/></w:font>
<w:font w:name="Times New Roman"><w:charset w:val="CC"/><w:family w:val="roman"/><w:pitch w:val="variable"/></w:font>
<w:font w:name="Courier New"><w:charset w:val="CC"/><w:family w:val="modern"/><w:pitch w:val="fixed"/></w:font>
</w:fonts>"#
    )
}
