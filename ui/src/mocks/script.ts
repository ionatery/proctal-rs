/** Scripted answer used by the mock backend: heading, list, python block, `$$` equation, table. */
export const MOCK_QUESTION = 'How would you find the two numbers in a list that add up to a target?';

export const MOCK_ANSWER = `## Use a hash map

Walk the list once and remember what you have already seen:

- For each number \`x\`, the partner you need is \`target - x\`.
- If the partner is in the map, you are done.
- Otherwise store \`x\` with its index and move on.

\`\`\`python
def two_sum(nums: list[int], target: int) -> tuple[int, int] | None:
    seen: dict[int, int] = {}
    for i, x in enumerate(nums):
        if (j := seen.get(target - x)) is not None:
            return j, i
        seen[x] = i
    return None
\`\`\`

The running time is linear, because each element is visited once:

$$
T(n) = \\sum_{i=1}^{n} O(1) = O(n)
$$

| Approach | Time | Space |
| --- | --- | --- |
| Brute force | $O(n^2)$ | $O(1)$ |
| Hash map | $O(n)$ | $O(n)$ |

Mention the trade-off: you spend memory to buy speed. See [the Wikipedia page](https://en.wikipedia.org/wiki/Hash_table) for background.
`;

/** Split into small, uneven chunks, like the engine's 30 ms coalescing would deliver. */
export function chunk(text: string): string[] {
  const out: string[] = [];
  const sizes = [3, 7, 5, 11, 4, 9, 6];
  let i = 0;
  let k = 0;
  while (i < text.length) {
    const n = sizes[k++ % sizes.length]!;
    out.push(text.slice(i, i + n));
    i += n;
  }
  return out;
}

export const MOCK_CAPTIONS = [
  { speaker: 'Interviewer', text: 'Thanks for joining. Let us start with an array problem.' },
  { speaker: 'Interviewer', text: MOCK_QUESTION },
  { speaker: 'Candidate', text: 'Sure, I would start by clarifying the constraints.' },
] as const;

export const MOCK_PRACTICE_QUESTIONS = [
  { category: 'Behavioural', text: 'Tell me about a time you disagreed with a teammate. How did you resolve it?' },
  { category: 'System design', text: 'Design a URL shortener that handles ten thousand writes per second.' },
  { category: 'Coding', text: MOCK_QUESTION },
] as const;

export const MOCK_PRACTICE_ANSWER =
  'I would start by clarifying the constraints, then store each number in a hash map as I walk the list, so every lookup for the partner is constant time.';

export const MOCK_FEEDBACK = {
  scores: [
    { criterion: 'Structure', score: 4, note: 'Clear opening and a logical order.' },
    { criterion: 'Specificity', score: 3, note: 'Needs a concrete example from your work.' },
    { criterion: 'Technical depth', score: 4, note: 'Correct complexity analysis.' },
    { criterion: 'Communication', score: 5, note: 'Calm and easy to follow.' },
  ],
  worked: ['You asked about constraints before answering.', 'You named the time and space trade-off.'],
  improve: ['Give one concrete number from a past project.', 'Close with the result, not only the method.'],
  model_answer: MOCK_ANSWER,
};

/** Likely interviewer follow-ups, as `EngineEvent::Suggestions` delivers them. */
export const MOCK_SUGGESTIONS = ['What is the time complexity?', 'How would you handle collisions?', 'Can you do it in O(1) space?'];
