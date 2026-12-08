<script setup lang="ts">
import { nextTick, ref, watch } from 'vue';
import { NButton, NInput, NPopconfirm, NTag, NTooltip } from 'naive-ui';
import AppIcon from './AppIcon.vue';
import { displayName, formatDuration, formatPackets, runRange, type RunInfo } from './records';

const props = defineProps<{
  runs: RunInfo[];
  loading: boolean;
  error: string;
  viewingId: number | null;
  currentId: number | null;
  sessionActive: boolean;
  /** 从侧栏点「重命名」时指向要编辑的行，消费后由父组件清空。 */
  renameId: number | null;
  /** run id → 该组里当前被取消勾选的目标数。 */
  uncheckedCounts: Record<number, number>;
}>();

const emit = defineEmits<{
  view: [run: RunInfo];
  resume: [run: RunInfo];
  exportRun: [run: RunInfo];
  remove: [run: RunInfo];
  rename: [run: RunInfo, name: string];
  refresh: [];
  renameDone: [];
}>();

const editing = ref<number | null>(null);
const draft = ref('');
const tableEl = ref<HTMLTableElement | null>(null);

async function begin(run: RunInfo): Promise<void> {
  editing.value = run.id;
  draft.value = run.name;
  // 同一列表里切换编辑行时元素顺序不固定，直接从表格里取当前输入框更稳。
  await nextTick();
  const input = tableEl.value?.querySelector<HTMLInputElement>('.rename-input input');
  input?.focus();
  input?.select();
}

function commit(run: RunInfo): void {
  if (editing.value !== run.id) return;
  editing.value = null;
  const name = draft.value.trim();
  if (name && name !== run.name) emit('rename', run, name);
}

function cancel(): void {
  editing.value = null;
}

/** 侧栏发起的重命名：等列表就绪后打开行内输入框。 */
watch(() => [props.renameId, props.runs] as const, () => {
  if (props.renameId === null) return;
  const run = props.runs.find((item) => item.id === props.renameId);
  if (!run) return;
  void begin(run);
  emit('renameDone');
}, { immediate: true });
</script>

<template>
  <div class="page results-page">
    <header class="page-head">
      <div>
        <h1>保存结果列表</h1>
        <p>点「结束监测」会把当前结果按结束时间命名保存；已结束的结果可以继续累加，也可以在这里改名或删除。</p>
      </div>
      <NButton size="small" :loading="props.loading" @click="emit('refresh')">
        <template #icon><AppIcon name="refresh" :size="14" /></template>
        {{ props.loading ? '读取中…' : '刷新' }}
      </NButton>
    </header>

    <p v-if="props.error" class="notice error" role="alert">{{ props.error }}</p>

    <div class="panel results-panel">
      <div class="results-body">
        <table v-if="props.runs.length" ref="tableEl" class="results-table" aria-label="保存的结果列表">
          <thead>
            <tr>
              <th scope="col">名称</th>
              <th scope="col">时间</th>
              <th scope="col">时长</th>
              <th scope="col">每目标包数</th>
              <th scope="col">目标</th>
              <th scope="col">样本</th>
              <th scope="col"><span class="visually-hidden">操作</span></th>
            </tr>
          </thead>
          <tbody>
            <tr
              v-for="run in props.runs"
              :key="run.id"
              :class="{ viewing: run.id === props.viewingId, current: run.id === props.currentId }"
            >
              <td class="result-name">
                <NInput
                  v-if="editing === run.id"
                  v-model:value="draft"
                  class="rename-input"
                  size="tiny"
                  :maxlength="60"
                  aria-label="结果名称"
                  @keydown.enter.prevent="commit(run)"
                  @keydown.esc.prevent="cancel"
                  @blur="commit(run)"
                />
                <div v-else class="result-name-wrap">
                  <button
                    type="button"
                    class="name-button"
                    :title="'点击重命名 · ' + runRange(run)"
                    @click="begin(run)"
                  >
                    {{ displayName(run) }}
                  </button>
                  <NTag
                    v-if="run.endedAt === null"
                    size="small"
                    type="success"
                    round
                    :bordered="false"
                    class="run-status-tag"
                  >
                    进行中
                  </NTag>
                </div>
              </td>
              <td class="muted">{{ runRange(run) }}</td>
              <td>{{ formatDuration(run.startedAt, run.endedAt ?? Date.now()) }}</td>
              <td>{{ formatPackets(run.packets) }}</td>
              <td>
                {{ run.targetCount }}<span v-if="props.uncheckedCounts[run.id]" class="run-note">（{{ props.uncheckedCounts[run.id] }} 个未勾选）</span>
              </td>
              <td>{{ run.sampleCount }}</td>
              <td class="result-actions">
                <div class="result-actions-group">
                  <NTooltip :delay="250">
                    <template #trigger>
                      <NButton
                        size="tiny"
                        quaternary
                        type="primary"
                        :disabled="!run.sampleCount"
                        @click="emit('view', run)"
                      >
                        查看
                      </NButton>
                    </template>
                    {{ props.sessionActive ? '结束当前分组并查看该结果' : '查看该结果的统计与趋势' }}
                  </NTooltip>
                  <NTooltip :delay="250">
                    <template #trigger>
                      <NButton
                        size="tiny"
                        quaternary
                        :disabled="!run.sampleCount"
                        @click="emit('resume', run)"
                      >
                        继续
                      </NButton>
                    </template>
                    {{ props.sessionActive ? '结束当前分组并继续该结果' : '继续往这组累加样本' }}
                  </NTooltip>
                  <NButton
                    size="tiny"
                    quaternary
                    :disabled="!run.sampleCount"
                    @click="emit('exportRun', run)"
                  >
                    导出
                  </NButton>
                  <NPopconfirm
                    :disabled="props.sessionActive"
                    placement="left"
                    :positive-button-props="{ type: 'error', size: 'tiny' }"
                    :negative-button-props="{ size: 'tiny' }"
                    positive-text="删除"
                    negative-text="取消"
                    @positive-click="emit('remove', run)"
                  >
                    <template #trigger>
                      <NButton
                        size="tiny"
                        quaternary
                        type="error"
                        :title="props.sessionActive ? '请先结束当前监测' : '删除结果及其样本'"
                        :disabled="props.sessionActive"
                      >
                        删除
                      </NButton>
                    </template>
                    确定删除结果「{{ displayName(run) }}」及其 {{ run.sampleCount }} 条样本？
                  </NPopconfirm>
                </div>
              </td>
            </tr>
          </tbody>
        </table>
        <p v-else-if="props.loading" class="empty">正在读取结果…</p>
        <p v-else class="empty">还没有保存的结果。开始监测后点「结束监测」，就会在这里生成一条结果。</p>
      </div>
    </div>

    <p class="table-note">删除目标会同时删除它在所有结果里的样本；结果组本身需要在这里手动删除。</p>
  </div>
</template>
