const NOTES = [
  { id: "n-1", title: "Release checklist", subtitle: "Updated yesterday" },
  { id: "n-2", title: "한국어 메모", subtitle: "두 번째 노트" },
  { id: "n-3", title: "Design review", subtitle: undefined },
];

export function findNotes(query: string) {
  return NOTES.filter(({ title }) => title.toLowerCase().includes(query.toLowerCase())).map(
    ({ id, title, subtitle }) => ({
      id,
      title,
      subtitle,
      identifier: id.toUpperCase(),
      url: `https://example.com/${id}`,
      text: `# ${title}\n\nThe text of ${id}.`,
      resourceType: "note",
    }),
  );
}
