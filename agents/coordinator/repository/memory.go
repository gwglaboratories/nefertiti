package repository

import (
	"sync"
	"time"

	"agents/coordinator/models"
)

const (
	defaultMaxMessagesPerContext = 200
	defaultContextTTL            = 30 * time.Minute
)

// MemoryRepository is a zero-retention, volatile RAM-only ConversationRepository.
// Zero conversation history is ever written to disk, and expired contexts are pruned automatically.
type MemoryRepository struct {
	mu          sync.RWMutex
	messages    map[string][]models.Message
	lastTouched map[string]time.Time
	maxPerCtx   int
	ttl         time.Duration
}

// NewMemoryRepository creates a volatile in-memory conversation store.
func NewMemoryRepository() *MemoryRepository {
	return &MemoryRepository{
		messages:    make(map[string][]models.Message),
		lastTouched: make(map[string]time.Time),
		maxPerCtx:   defaultMaxMessagesPerContext,
		ttl:         defaultContextTTL,
	}
}

func (m *MemoryRepository) Init() error {
	return nil
}

func (m *MemoryRepository) pruneExpiredLocked(now time.Time) {
	if m.ttl <= 0 {
		return
	}
	for ctxID, ts := range m.lastTouched {
		if now.Sub(ts) > m.ttl {
			delete(m.messages, ctxID)
			delete(m.lastTouched, ctxID)
		}
	}
}

func (m *MemoryRepository) SaveMessage(contextID, taskID, role, content string) error {
	m.mu.Lock()
	defer m.mu.Unlock()

	now := time.Now().UTC()
	m.pruneExpiredLocked(now)

	list := append(m.messages[contextID], models.Message{
		ContextID: contextID,
		TaskID:    taskID,
		Role:      role,
		Content:   content,
		CreatedOn: now,
	})
	if m.maxPerCtx > 0 && len(list) > m.maxPerCtx {
		list = list[len(list)-m.maxPerCtx:]
	}
	m.messages[contextID] = list
	m.lastTouched[contextID] = now
	return nil
}

func (m *MemoryRepository) GetHistory(contextID string) ([]models.Message, error) {
	m.mu.Lock()
	defer m.mu.Unlock()

	now := time.Now().UTC()
	m.pruneExpiredLocked(now)

	src := m.messages[contextID]
	if len(src) == 0 {
		return nil, nil
	}
	m.lastTouched[contextID] = now
	out := make([]models.Message, len(src))
	copy(out, src)
	return out, nil
}

// Close purges all volatile conversation messages from RAM immediately.
func (m *MemoryRepository) Close() error {
	m.mu.Lock()
	defer m.mu.Unlock()

	for k, list := range m.messages {
		for i := range list {
			list[i].Content = ""
		}
		delete(m.messages, k)
	}
	m.messages = make(map[string][]models.Message)
	m.lastTouched = make(map[string]time.Time)
	return nil
}
