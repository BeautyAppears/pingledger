<script setup lang="ts">
import { nextTick, ref, watch } from 'vue';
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
  const input = tableEl.value?.querySelector<HTMLInputElement>('input.name');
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
      <button type="button" :disabled="props.loading" @click="emit('refresh')">
        {{ props.loading ? '读取中…' : '刷新' }}
      </button>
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
            <tr v-for="run in props.runs" :key="run.id"
              :class="{ viewing: run.id === props.viewingId, current: run.id === props.currentId }">
              <td class="result-name">
                <input v-if="editing === run.id" v-model="draft" class="name"
                  maxlength="60" aria-label="结果名称" @keydown.enter.prevent="commit(run)"
                  @keydown.esc.prevent="cancel" @blur="commit(run)">
                <template v-else>
                  <button type="button" class="name-button"
                    :title="'点击重命名 · ' + runRange(run)" @click="begin(run)">
                    {{ displayName(run) }}
                  </button>
                  <span v-if="run.endedAt === null" class="run-flag">进行中</span>
                </template>
              </td>
              <td class="muted">{{ runRange(run) }}</td>
              <td>{{ formatDuration(run.startedAt, run.endedAt ?? Date.now()) }}</td>
              <td>{{ formatPackets(run.packets) }}</td>
              <td>{{ run.targetCount }}<span v-if="props.uncheckedCounts[run.id]" class="run-note">（{{ props.uncheckedCounts[run.id] }} 个未勾选）</span></td>
              <td>{{ run.sampleCount }}</td>
              <td class="result-actions">
                <button type="button" :disabled="!run.sampleCount"
                  :title="props.sessionActive ? '结束当前分组并查看该结果' : '查看该结果的统计与趋势'"
                  @click="emit('view', run)">查看</button>
                <button type="button" :disabled="!run.sampleCount"
                  :title="props.sessionActive ? '结束当前分组并继续该结果' : '继续往这组累加样本'"
                  @click="emit('resume', run)">继续</button>
                <button type="button" :disabled="!run.sampleCount" @click="emit('exportRun', run)">导出</button>
                <button type="button" class="danger" :disabled="props.sessionActive"
                  :title="props.sessionActive ? '请先结束当前监测' : '删除结果及其样本'"
                  @click="emit('remove', run)">删除</button>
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
