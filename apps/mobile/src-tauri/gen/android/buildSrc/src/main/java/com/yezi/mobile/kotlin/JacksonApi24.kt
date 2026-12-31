import com.android.build.api.instrumentation.AsmClassVisitorFactory
import com.android.build.api.instrumentation.ClassContext
import com.android.build.api.instrumentation.ClassData
import com.android.build.api.instrumentation.InstrumentationParameters
import org.objectweb.asm.ClassVisitor
import org.objectweb.asm.MethodVisitor
import org.objectweb.asm.Opcodes

// Jackson probes optional java.beans support during ObjectMapper initialization.
// Its exception classifier references a type missing on Android 7 (API 24–25).
abstract class JacksonApi24 : AsmClassVisitorFactory<InstrumentationParameters.None> {
    override fun isInstrumentable(classData: ClassData) =
        classData.className == "com.fasterxml.jackson.databind.util.ExceptionUtil"

    override fun createClassVisitor(classContext: ClassContext, nextClassVisitor: ClassVisitor) =
        object : ClassVisitor(Opcodes.ASM9, nextClassVisitor) {
            override fun visitMethod(
                access: Int, name: String, descriptor: String, signature: String?, exceptions: Array<out String>?
            ): MethodVisitor {
                val method = super.visitMethod(access, name, descriptor, signature, exceptions)
                if (name != "isFatal" || descriptor != "(Ljava/lang/Throwable;)Z") return method
                return object : MethodVisitor(Opcodes.ASM9, method) {
                    override fun visitTypeInsn(opcode: Int, type: String) {
                        if (opcode == Opcodes.INSTANCEOF && type == "java/lang/BootstrapMethodError") {
                            visitMethodInsn(
                                Opcodes.INVOKESTATIC, "com/yezi/mobile/JacksonCompatKt",
                                "isBootstrapFailure", "(Ljava/lang/Throwable;)Z", false
                            )
                        } else {
                            super.visitTypeInsn(opcode, type)
                        }
                    }
                }
            }
        }
}
