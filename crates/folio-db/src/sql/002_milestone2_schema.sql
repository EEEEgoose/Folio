-- Folio Local-First SQLite Schema (v002: 里程碑 2 核心科研四件套补全列与索引)

ALTER TABLE projects ADD COLUMN exemption_rule_note TEXT NOT NULL DEFAULT '';
ALTER TABLE projects ADD COLUMN proposal_history TEXT NOT NULL DEFAULT '[]';
ALTER TABLE projects ADD COLUMN evaluation_grade TEXT NOT NULL DEFAULT '';
ALTER TABLE projects ADD COLUMN related_codes TEXT NOT NULL DEFAULT '';
CREATE INDEX IF NOT EXISTS idx_projects_short_code ON projects(short_code, deleted_at);

ALTER TABLE writings ADD COLUMN external_doc_url TEXT NOT NULL DEFAULT '';
ALTER TABLE writings ADD COLUMN estimated_weeks INTEGER NOT NULL DEFAULT 0;
ALTER TABLE writings ADD COLUMN related_codes TEXT NOT NULL DEFAULT '';
ALTER TABLE writings ADD COLUMN venue_tier_note TEXT NOT NULL DEFAULT '';
CREATE INDEX IF NOT EXISTS idx_writings_short_code ON writings(short_code, deleted_at);

ALTER TABLE writing_submission_rounds ADD COLUMN submission_channel TEXT NOT NULL DEFAULT '';
ALTER TABLE writing_submission_rounds ADD COLUMN manuscript_code TEXT NOT NULL DEFAULT '';
ALTER TABLE writing_submission_rounds ADD COLUMN peer_reviewer_count INTEGER;
ALTER TABLE writing_submission_rounds ADD COLUMN fee_note TEXT NOT NULL DEFAULT '';
CREATE INDEX IF NOT EXISTS idx_submission_rounds_writing ON writing_submission_rounds(writing_id, round_number);

ALTER TABLE achievements ADD COLUMN lab_members_json TEXT NOT NULL DEFAULT '[]';
ALTER TABLE achievements ADD COLUMN related_codes TEXT NOT NULL DEFAULT '';
CREATE INDEX IF NOT EXISTS idx_achievements_short_code ON achievements(short_code, deleted_at);

ALTER TABLE assessment_profiles ADD COLUMN configured_by TEXT NOT NULL DEFAULT 'desktop';
CREATE INDEX IF NOT EXISTS idx_topic_notes_entity ON entity_topic_notes(entity_type, entity_id);
