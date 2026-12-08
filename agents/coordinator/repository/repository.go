package repository

import "agents/coordinator/models"

// ConversationRepository defines methods to load and save conversations
type ConversationRepository interface {
	Init() error
	SaveMessage(contextID, taskID, role, content string) error
	GetHistory(contextID string) ([]models.Message, error)
	Close() error
}
