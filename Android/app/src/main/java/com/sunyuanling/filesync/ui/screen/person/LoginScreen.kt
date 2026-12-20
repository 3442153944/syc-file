package com.sunyuanling.filesync.ui.screen.person

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.ui.platform.LocalContext
import com.sunyuanling.filesync.AppConfig
import com.sunyuanling.filesync.core.DevicePairing
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.Login
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.navigation.NavController
import com.sunyuanling.filesync.api.user.LoginParams
import com.sunyuanling.filesync.api.user.UserApi
import com.sunyuanling.filesync.api.user.UserInfo
import com.sunyuanling.filesync.network.Request
import com.sunyuanling.filesync.router.HomeDestination
import com.sunyuanling.filesync.router.LoginDestination
import com.sunyuanling.filesync.router.SettingsDestination
import com.sunyuanling.filesync.ui.viewModel.user.UserStore
import kotlinx.coroutines.launch

@Composable
fun LoginScreen(
    navController: NavController,
    modifier: Modifier = Modifier,
    onLoginSuccess: ((UserInfo) -> Unit)? = null
) {
    var username by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    var rememberPassword by remember { mutableStateOf(false) }
    var passwordVisible by remember { mutableStateOf(false) }
    var isLoading by remember { mutableStateOf(false) }
    var errorMsg by remember { mutableStateOf("") }
    val context = LocalContext.current.applicationContext
    var pairingCode by remember(username) { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    val focusManager = LocalFocusManager.current

    LaunchedEffect(Unit) {
        Request.getSavedCredentials()?.let { (savedUsername, savedPassword, remember) ->
            username = savedUsername
            password = savedPassword
            rememberPassword = remember
        }
    }

    Box(
        modifier = modifier
            .fillMaxSize()
            .padding(24.dp),
        contentAlignment = Alignment.Center
    ) {
        Card(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp),
            elevation = CardDefaults.cardElevation(defaultElevation = 4.dp)
        ) {
            Column(
                modifier = Modifier.verticalScroll(rememberScrollState()).padding(24.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(16.dp)
            ) {
                Icon(
                    imageVector = Icons.Default.AccountCircle,
                    contentDescription = null,
                    modifier = Modifier.size(80.dp),
                    tint = MaterialTheme.colorScheme.primary
                )

                Text(
                    text = "登录",
                    fontSize = 24.sp,
                    fontWeight = FontWeight.Bold
                )

                OutlinedTextField(
                    value = username,
                    onValueChange = { username = it },
                    label = { Text("用户名") },
                    leadingIcon = { Icon(Icons.Default.Person, contentDescription = null) },
                    modifier = Modifier.fillMaxWidth(),
                    singleLine = true,
                    enabled = !isLoading,
                    keyboardOptions = KeyboardOptions(
                        keyboardType = KeyboardType.Text,
                        imeAction = ImeAction.Next,
                        autoCorrect = false
                    ),
                    keyboardActions = KeyboardActions(
                        onNext = { focusManager.moveFocus(FocusDirection.Down) }
                    )
                )

                OutlinedTextField(
                    value = password,
                    onValueChange = { password = it },
                    label = { Text("密码") },
                    leadingIcon = { Icon(Icons.Default.Lock, contentDescription = null) },
                    trailingIcon = {
                        IconButton(onClick = { passwordVisible = !passwordVisible }) {
                            Icon(
                                imageVector = if (passwordVisible) Icons.Default.Visibility else Icons.Default.VisibilityOff,
                                contentDescription = if (passwordVisible) "隐藏密码" else "显示密码"
                            )
                        }
                    },
                    visualTransformation = if (passwordVisible) VisualTransformation.None else PasswordVisualTransformation(),
                    modifier = Modifier.fillMaxWidth(),
                    singleLine = true,
                    enabled = !isLoading,
                    keyboardOptions = KeyboardOptions(
                        keyboardType = KeyboardType.Password,
                        imeAction = ImeAction.Done
                    ),
                    keyboardActions = KeyboardActions(
                        onDone = { focusManager.clearFocus() }
                    )
                )

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.Start,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Checkbox(
                        checked = rememberPassword,
                        onCheckedChange = { rememberPassword = it },
                        enabled = !isLoading
                    )
                    Text(
                        text = "记住密码",
                        modifier = Modifier.padding(start = 4.dp)
                    )
                }

                Button(
                    onClick = {
                        scope.launch {
                            isLoading = true
                            errorMsg = ""

                            val result = UserApi.login(LoginParams(
                                username = username,
                                password = password,
                                deviceId = Request.deviceId()
                            ))

                            result.onSuccess { response ->
                                if (response.code == 200) {
                                    Request.saveCredentials(username, password, rememberPassword)
                                    response.data?.user?.let { UserStore.setCurrent(it) }
                                    if (onLoginSuccess != null) {
                                        val user = response.data?.user
                                        if (user != null) {
                                            onLoginSuccess(UserInfo(
                                                id = user.id,
                                                username = user.username,
                                                email = user.email,
                                                phone = user.phone,
                                                avatar = user.avatar,
                                                role = user.role,
                                                status = user.status,
                                                lastLogin = user.lastLogin
                                            ))
                                        }
                                    } else {
                                        navController.navigate(HomeDestination) {
                                            popUpTo(0) { inclusive = true }
                                        }
                                    }
                                } else {
                                    errorMsg = response.message
                                }
                            }.onFailure { error ->
                                errorMsg = error.message ?: "登录失败"
                            }

                            isLoading = false
                        }
                    },
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(50.dp),
                    enabled = !isLoading && username.isNotBlank() && password.isNotBlank()
                ) {
                    if (isLoading) {
                        CircularProgressIndicator(
                            modifier = Modifier.size(24.dp),
                            color = MaterialTheme.colorScheme.onPrimary,
                            strokeWidth = 2.dp
                        )
                    } else {
                        Icon(
                            imageVector = Icons.AutoMirrored.Filled.Login,
                            contentDescription = null,
                            modifier = Modifier.size(20.dp)
                        )
                        Spacer(modifier = Modifier.width(8.dp))
                        Text("登录", fontSize = 16.sp)
                    }
                }

                pairingCode?.let {
                    Text("配对码  $it", style = MaterialTheme.typography.titleLarge)
                    Text("请在服务器控制台的「设备授权」中核对账户和配对码，批准后点击下方按钮。", fontSize = 14.sp)
                }
                OutlinedButton(
                    modifier = Modifier.fillMaxWidth(),
                    enabled = !isLoading && username.isNotBlank(),
                    onClick = {
                        val name = username.trim()
                        val base = AppConfig.getBaseUrl()
                        val confirmed = pairingCode
                        isLoading = true
                        errorMsg = ""
                        scope.launch {
                            try {
                                when (val result = DevicePairing.submit(context, base, name, confirmed)) {
                                    is DevicePairing.Result.Pending -> pairingCode = result.code
                                    is DevicePairing.Result.SignedIn -> {
                                        Request.savePairedSession(base, name, result.data.token)
                                        UserStore.setCurrent(result.data.user)
                                        if (onLoginSuccess != null) onLoginSuccess(result.data.user)
                                        else navController.navigate(HomeDestination) {
                                            popUpTo(0) { inclusive = true }
                                        }
                                    }
                                }
                            } catch (e: kotlinx.coroutines.CancellationException) {
                                throw e
                            } catch (e: Exception) {
                                errorMsg = e.message ?: "配对失败"
                            } finally {
                                isLoading = false
                            }
                        }
                    }
                ) { Text(if (pairingCode == null) "使用设备配对登录" else "已核对配对码并批准，登录") }
                if (pairingCode != null) {
                    TextButton(enabled = !isLoading, onClick = { pairingCode = null }) { Text("取消或重新申请") }
                }

                // 分割线
                HorizontalDivider()

                // 服务器设置入口（新增）
                OutlinedButton(
                    onClick = { navController.navigate(SettingsDestination) },
                    modifier = Modifier.fillMaxWidth()
                ) {
                    Icon(
                        imageVector = Icons.Default.Dns,
                        contentDescription = null,
                        modifier = Modifier.size(18.dp)
                    )
                    Spacer(modifier = Modifier.width(8.dp))
                    Text("服务器设置", fontSize = 14.sp)
                }

                if (errorMsg.isNotEmpty()) {
                    Text(
                        text = errorMsg,
                        color = MaterialTheme.colorScheme.error,
                        fontSize = 14.sp
                    )
                }
            }
        }
    }
}