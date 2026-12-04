import { SKILLS } from "@exp/domain-contract/skills"

// #EXP-2422: the Skills labels route options read (page titles), apart from
// the settings components so a route's head never loads them.
export const SKILLS_TITLE = SKILLS.title
export const NEW_SKILL_LABEL = SKILLS.list.newButton
