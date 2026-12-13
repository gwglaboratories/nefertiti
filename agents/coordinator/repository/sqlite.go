package repository

import (
	"database/sql"
	"fmt"
	"net/url"
	"os"
	"strings"

	"agents/coordinator/models"
	_ "github.com/mutecomm/go-sqlcipher/v4"
)

type SQLiteRepository struct {
	db *sql.DB
}

// ValidateSQLCipherKey enforces a strong, non-placeholder SQLCIPHER_KEY when disk persistence is enabled.
func ValidateSQLCipherKey(rawKey string) (string, error) {
	key := strings.TrimSpace(rawKey)
	if key == "" {
		return "", fmt.Errorf("SQLCIPHER_KEY is required when disk persistence (COORDINATOR_PERSIST_DB=true) is enabled")
	}
	lower := strings.ToLower(key)
	for _, forbidden := range []string{
		"change-me-in-production",
		"change-me-sqlcipher-key",
		"your-sqlcipher-encryption-key-here",
	} {
		if lower == forbidden {
			return "", fmt.Errorf("SQLCIPHER_KEY must not use a default/placeholder value")
		}
	}
	if len(key) < 16 {
		return "", fmt.Errorf("SQLCIPHER_KEY must be at least 16 characters long")
	}
	return key, nil
}

// NewSQLiteRepository creates and initializes a new encrypted SQLite/SQLCipher repository.
// Fails closed if SQLCIPHER_KEY is unset, weak, or a known placeholder.
func NewSQLiteRepository(dbPath string) (ConversationRepository, error) {
	rawKey, err := ValidateSQLCipherKey(os.Getenv("SQLCIPHER_KEY"))
	if err != nil {
		return nil, err
	}
	key := url.QueryEscape(rawKey)
	dsn := fmt.Sprintf("%s?_pragma_key=%s&_pragma_cipher_page_size=4096", dbPath, key)
	db, err := sql.Open("sqlite3", dsn)
	if err != nil {
		return nil, fmt.Errorf("failed to open database: %w", err)
	}

	repo := &SQLiteRepository{db: db}
	if err := repo.Init(); err != nil {
		db.Close()
		return nil, err
	}

	return repo, nil
}

func (s *SQLiteRepository) Init() error {
	query := `
	CREATE TABLE IF NOT EXISTS messages (
		context_id TEXT NOT NULL,
		task_id TEXT NOT NULL,
		role TEXT NOT NULL,
		content TEXT NOT NULL,
		created_on DATETIME DEFAULT CURRENT_TIMESTAMP
	);
	CREATE INDEX IF NOT EXISTS idx_context_id ON messages(context_id);
	`
	_, err := s.db.Exec(query)
	if err != nil {
		return fmt.Errorf("failed to initialize database: %w", err)
	}
	return nil
}

func (s *SQLiteRepository) SaveMessage(contextID, taskID, role, content string) error {
	query := `INSERT INTO messages (context_id, task_id, role, content) VALUES (?, ?, ?, ?)`
	_, err := s.db.Exec(query, contextID, taskID, role, content)
	if err != nil {
		return fmt.Errorf("failed to save message: %w", err)
	}
	return nil
}

func (s *SQLiteRepository) GetHistory(contextID string) ([]models.Message, error) {
	query := `SELECT context_id, task_id, role, content, created_on FROM messages WHERE context_id = ? ORDER BY created_on ASC`
	rows, err := s.db.Query(query, contextID)
	if err != nil {
		return nil, fmt.Errorf("failed to query history: %w", err)
	}
	defer rows.Close()

	var history []models.Message
	for rows.Next() {
		var m models.Message
		if err := rows.Scan(&m.ContextID, &m.TaskID, &m.Role, &m.Content, &m.CreatedOn); err != nil {
			return nil, err
		}
		history = append(history, m)
	}
	return history, nil
}

func (s *SQLiteRepository) Close() error {
	if s.db != nil {
		return s.db.Close()
	}
	return nil
}
