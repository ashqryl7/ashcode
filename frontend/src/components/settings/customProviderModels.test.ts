import { describe, expect, it } from 'vitest'
import { buildProviderModels, normalizeModelRef } from './customProviderModels'

describe('customProviderModels', () => {
  it('strips the provider id prefix and preserves the router model id', () => {
    expect(normalizeModelRef('wandb', 'wandb/deepseek-ai/DeepSeek-V4.1-Flash-1214')).toEqual({
      key: 'deepseek-ai/DeepSeek-V4.1-Flash-1214',
      modelID: 'wandb/deepseek-ai/DeepSeek-V4.1-Flash-1214',
    })
  })

  it('keeps a gateway prefix that does not match the provider id', () => {
    expect(normalizeModelRef('ashrouter', 'wandb/deepseek-ai/DeepSeek-V4.1-Flash-1214')).toEqual({
      key: 'wandb/deepseek-ai/DeepSeek-V4.1-Flash-1214',
    })
  })

  it('saves discovered limits, capabilities and reasoning variants on the model entry', () => {
    const models = buildProviderModels(
      ['wandb/deepseek-ai/DeepSeek-V4.1-Flash-1214'],
      'wandb',
      {},
      {
        'wandb/deepseek-ai/DeepSeek-V4.1-Flash-1214': {
          id: 'wandb/deepseek-ai/DeepSeek-V4.1-Flash-1214',
          name: 'DeepSeek V4.1 Flash 1214',
          limit: { context: 1048576, output: 1048576 },
          capabilities: {
            tools: true,
            input: ['text', 'image'],
            output: ['text'],
            reasoning: { supported: true, effort: ['low', 'high', 'max'] },
          },
          variants: [{ id: 'none', body: { chat_template_kwargs: { enable_thinking: false } } }],
        },
      },
    )

    const entry = models['deepseek-ai/DeepSeek-V4.1-Flash-1214']
    expect(entry.modelID).toBe('wandb/deepseek-ai/DeepSeek-V4.1-Flash-1214')
    expect(entry.name).toBe('DeepSeek V4.1 Flash 1214')
    expect(entry.limit).toEqual({ context: 1048576, output: 1048576 })
    expect(entry.capabilities?.reasoning).toEqual({
      supported: true,
      effort: ['low', 'high', 'max'],
    })
    expect(entry.variants).toEqual([
      { id: 'none', body: { chat_template_kwargs: { enable_thinking: false } } },
    ])
  })

  it('migrates legacy prefixed model keys when saving an existing provider', () => {
    const models = buildProviderModels(
      ['wandb/deepseek-ai/DeepSeek-V4.1-Flash-1214'],
      'wandb',
      {
        'wandb/deepseek-ai/DeepSeek-V4.1-Flash-1214': {
          name: 'My DeepSeek',
        },
      },
      {},
    )

    expect(Object.keys(models)).toEqual(['deepseek-ai/DeepSeek-V4.1-Flash-1214'])
    expect(models['deepseek-ai/DeepSeek-V4.1-Flash-1214']).toEqual({
      name: 'My DeepSeek',
      modelID: 'wandb/deepseek-ai/DeepSeek-V4.1-Flash-1214',
    })
  })

  it('finds gateway metadata for an existing bare picker key with a saved modelID', () => {
    const models = buildProviderModels(
      ['deepseek-ai/DeepSeek-V4.1-Flash-1214'],
      'wandb',
      {
        'deepseek-ai/DeepSeek-V4.1-Flash-1214': {
          name: 'DeepSeek',
          modelID: 'wandb/deepseek-ai/DeepSeek-V4.1-Flash-1214',
        },
      },
      {
        'wandb/deepseek-ai/DeepSeek-V4.1-Flash-1214': {
          id: 'wandb/deepseek-ai/DeepSeek-V4.1-Flash-1214',
          limit: { context: 1048576, output: 1048576 },
        },
      },
    )

    expect(models['deepseek-ai/DeepSeek-V4.1-Flash-1214']).toEqual({
      name: 'DeepSeek',
      modelID: 'wandb/deepseek-ai/DeepSeek-V4.1-Flash-1214',
      limit: { context: 1048576, output: 1048576 },
    })
  })

  it('merges newly discovered capabilities into an existing model entry', () => {
    const noneVariant = { id: 'none', body: { chat_template_kwargs: { enable_thinking: false } } }
    const models = buildProviderModels(
      ['deepseek-ai/DeepSeek-V4.1-Flash-1214'],
      'wandb',
      {
        'deepseek-ai/DeepSeek-V4.1-Flash-1214': {
          name: 'DeepSeek',
          modelID: 'wandb/deepseek-ai/DeepSeek-V4.1-Flash-1214',
          limit: { context: 1048576, output: 1048576 },
          capabilities: {
            tools: true,
            input: ['text', 'image'],
            output: ['text'],
            reasoning: { supported: true },
          },
          variants: [noneVariant],
        },
      },
      {
        'wandb/deepseek-ai/DeepSeek-V4.1-Flash-1214': {
          id: 'wandb/deepseek-ai/DeepSeek-V4.1-Flash-1214',
          capabilities: {
            tools: true,
            input: ['text', 'image'],
            output: ['text'],
            reasoning: { supported: true, effort: ['low', 'high', 'max'] },
          },
          variants: [noneVariant],
        },
      },
    )

    const entry = models['deepseek-ai/DeepSeek-V4.1-Flash-1214']
    expect(entry.capabilities?.reasoning).toEqual({
      supported: true,
      effort: ['low', 'high', 'max'],
    })
    expect(entry.variants).toHaveLength(1)
  })

  it('adds a readable fallback name for manual model ids', () => {
    const models = buildProviderModels(['custom-model'], 'my-provider', {}, {})
    expect(models['custom-model']).toEqual({ name: 'custom model' })
  })
})
