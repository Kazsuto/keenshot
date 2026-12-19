# Editorial guide

| Reader's question | Destination |
| --- | --- |
| What is KeenShot and how do I start? | README.md |
| How do I do this now? | USAGE.md |
| What can a script send or receive? | AUTOMATION.md |
| How is an editable project stored? | FORMAT.md |
| What changed in a release? | Release notes from the website changelog |

- Write in plain English for a Windows user. Lead with the task and the shortest working path. Use the exact control name, then say what happens. Define unfamiliar terms once.
- Number steps in order. Use tables for shortcuts and comparisons. Add a small annotated example or screenshot only when it clarifies an action. Give images useful alternative text.
- Keep optional variations in a labelled `<details>` block. Keep permissions, privacy limits, irreversible actions and recovery advice visible beside the relevant step.
- Keep current migration instructions only while users need them. Leave implementation details and release chronology out of the guide.
- Example: when arrow colours become configurable, revise the existing step to “Press `A`, drag an arrow and choose its colour in the toolbar.” Avoid a second paragraph announcing the change.
