<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue';
import { NButton, NInput, NModal, NSelect, type InputInst, type SelectOption } from 'naive-ui';
import AppIcon from './AppIcon.vue';
import { DEFAULT_GROUP } from './settings';

const show = defineModel<boolean>('show', { required: true });
const text = defineModel<string>('text', { required: true });
const group = defineModel<string>('group', { required: true });

const props = defineProps<{
  groups: string[];
  disabled: boolean;
  feedback: string;
}>();

const emit = defineEmits<{
  submit: [];
}>();

const inputRef = ref<InputInst | null>(null);

const groupOptions = computed<SelectOption[]>(() => {
  const names = new Set<string>([DEFAULT_GROUP]);
  for (const name of props.groups) {
    if (name.trim()) names.add(name);
  }
  if (group.value.trim()) names.add(group.value.trim());
  return [...names].map((name) => ({ label: name, value: name }));
});

const lineCount = computed(() => text.value
  .split(/\r?\n/)
  .map((line) => line.trim())
  .filter(Boolean).length);

function onKeydown(event: KeyboardEvent): void {
  if ((event.ctrlKey || event.metaKey) && event.key === 'Enter') {
    event.preventDefault();
    if (!props.disabled && text.value.trim()) emit('submit');
  }
}

watch(show, async (visible) => {
  if (!visible) return;
  await nextTick();
  inputRef.value?.focus();
});
</script>

<template>
  <NModal
    v-model:show="show"
    preset="card"
    size="small"
    title="批量添加目标"
    :bordered="false"
    :segmented="{ content: true, footer: 'soft' }"
    :style="{ width: 'min(540px, 92vw)' }"
    :mask-closable="true"
    :close-on-esc="true"
  >
    <div class="batch-modal-body">
      <div class="form-row">
        <div class="form-label-row">
          <span class="field-label">目标地址与备注</span>
          <span class="field-meta">
            {{ lineCount ? '已输入 ' + lineCount + ' 行' : '每行一个 IP 或域名，空格后可追加备注' }}
          </span>
        </div>
        <NInput
          ref="inputRef"
          v-model:value="text"
          type="textarea"
          size="small"
          :disabled="props.disabled"
          :autosize="{ minRows: 6, maxRows: 12 }"
          placeholder="每行一个地址，可追加备注&#10;1.1.1.1 Cloudflare DNS&#10;127.0.0.1 本机"
          @keydown="onKeydown"
        />
      </div>

      <div class="form-row">
        <div class="form-label-row">
          <span class="field-label">目标分组</span>
          <span class="field-meta">可选择已有分组，或直接输入新分组名并回车</span>
        </div>
        <NSelect
          v-model:value="group"
          size="small"
          filterable
          tag
          :disabled="props.disabled"
          :options="groupOptions"
          placeholder="选择已有分组或输入新建"
        />
      </div>

      <p v-if="props.feedback" class="batch-feedback" role="status">{{ props.feedback }}</p>
    </div>

    <template #footer>
      <div class="batch-modal-footer">
        <span class="field-meta">快捷键 Ctrl + Enter 提交</span>
        <div class="batch-modal-actions">
          <NButton size="small" @click="show = false">取消</NButton>
          <NButton
            size="small"
            type="primary"
            :disabled="props.disabled || !text.trim()"
            @click="emit('submit')"
          >
            <template #icon><AppIcon name="plus" :size="14" /></template>
            添加目标
          </NButton>
        </div>
      </div>
    </template>
  </NModal>
</template>
