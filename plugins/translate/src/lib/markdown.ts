import MarkdownIt from "markdown-it";

const markdown = new MarkdownIt({
  html: false,
  linkify: true,
  breaks: true,
  typographer: false,
});
markdown.disable("image");

markdown.renderer.rules.link_open = (tokens, index, options, _env, self) => {
  const token = tokens[index];
  if (token.attrIndex("target") < 0) token.attrPush(["target", "_blank"]);
  if (token.attrIndex("rel") < 0) token.attrPush(["rel", "noreferrer noopener"]);
  return self.renderToken(tokens, index, options);
};

export function renderMarkdown(text: string): string {
  return markdown.render(text);
}
