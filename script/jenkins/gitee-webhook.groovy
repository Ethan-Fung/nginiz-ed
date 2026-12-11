// 为 nginiz-ed 流水线任务配置 Gitee push webhook 触发器。
//
// 用法（Jenkins 脚本命令行，需管理员权限）：
//   1. 把下面的 SECRET 替换成与 Gitee 仓库 webhook 里“密码/Secret”相同的随机串；
//   2. 按需修改 JOB_NAME / BRANCH；
//   3. 粘贴到 “系统管理 → 脚本命令行”，点“运行”。
//
// 说明：
//   * Gitee 插件的 webhook URL 形如
//       http://<jenkins>/gitee-project/<任务名>
//     路径最后一段必须是 Jenkins 任务名；本脚本按 JOB_NAME 校验。
//   * 密码保存在任务的 GiteePushTrigger.secretToken 中（加密存储），
//     Gitee 会用 X-Gitee-Token 头带上它，Jenkins 侧校验不一致会返回 401。
//   * 该触发器是任务级配置（Gitee 插件没有 Jenkinsfile DSL），
//     重建任务后需要重新执行本脚本。

import com.gitee.jenkins.trigger.GiteePushTrigger
import com.gitee.jenkins.trigger.filter.BranchFilterType
import com.gitee.jenkins.trigger.filter.BuildInstructionFilterType
import jenkins.model.Jenkins

// ---- 配置 ----
def JOB_NAME = 'nginiz-ed'
def BRANCH = 'nginiz-ed-dev'
def SECRET = 'REPLACE_WITH_WEBHOOK_SECRET'
// --------------

def job = Jenkins.get().getItemByFullName(JOB_NAME)
if (job == null) {
    println "任务 ${JOB_NAME} 不存在，请先创建（见 script/jenkins/README.md）"
    return
}

def gitee = job.getTriggers().values().find { it instanceof GiteePushTrigger }
if (gitee == null) {
    gitee = new GiteePushTrigger()
    job.addTrigger(gitee)
}

gitee.setTriggerOnPush(true)
gitee.setTriggerOnCommitComment(false)
gitee.setTriggerOnOpenPullRequest(false)
gitee.setTriggerOnPipelineEvent(false)
gitee.setTriggerOnAcceptedPullRequest(false)
gitee.setTriggerOnUpdatePullRequest(false)
gitee.setTriggerOnClosedPullRequest(false)
gitee.setTriggerOnApprovedPullRequest(false)
gitee.setTriggerOnTestedPullRequest(false)
gitee.setTriggerOnNoteRequest(false)
gitee.setNoteRegex('')
gitee.setBuildInstructionFilterType(BuildInstructionFilterType.NONE)
gitee.setSkipWorkInProgressPullRequest(false)
gitee.setCiSkipFroTestNotRequired(false)
gitee.setCiBuildForDeleteRef(false)
gitee.setSkipLastCommitHasBeenBuild(false)
gitee.setSetBuildDescription(false)
gitee.setBranchFilterType(BranchFilterType.NameBasedFilter)
gitee.setIncludeBranchesSpec(BRANCH)
gitee.setExcludeBranchesSpec('')
gitee.setSecretToken(SECRET)
gitee.setCancelPendingBuildsOnUpdate(false)
gitee.setCancelIncompleteBuildOnSamePullRequest(false)
gitee.setIgnorePullRequestConflicts(false)
gitee.setPendingBuildName('')

job.save()

println '任务: ' + job.getFullName()
println 'Gitee webhook URL: ' + Jenkins.get().getRootUrl() + 'gitee-project/' + job.getName()
println '分支过滤: ' + BRANCH
println '触发器: ' + job.getTriggers().values().collect { it.class.simpleName }.sort().join(', ')
println 'DONE'
