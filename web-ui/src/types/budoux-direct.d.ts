declare module 'budoux-parser' {
  export class Parser {
    constructor(model: Record<string, Record<string, number>>);
    parse(sentence: string): string[];
  }
}

declare module 'budoux-zh-hans' {
  export const model: Record<string, Record<string, number>>;
}
